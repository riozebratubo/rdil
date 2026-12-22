//! docs/ANIMATION.md, "Testing animations" (DIL's animation_test.cpp): every step of the
//! guide's card, on rdil Test's virtual clock. frame() is one frame of ScreenOptions::dt
//! (1/60 s unless a test says otherwise), advance(ms) runs frames until that much virtual
//! time has passed, settle() runs them until nothing moves.

#![allow(warnings, clippy::all)]

include!(concat!(env!("OUT_DIR"), "/dil_app.rs"));

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};

/// DIL's settle() and its default cap.
fn settle<T: rdil_ui::Component>(s: &mut Screen<T>) -> bool {
    s.settle(2000)
}

// ---- step 1: the entrance and the fade ----

rdil_test!(FadeCard, enters_over_600_ms, {
    let mut s: Screen<fade_card::FadeCard> = Screen::new();
    s.frame();
    verify!(s.appear() < 0.2); // just started
    s.advance(300);
    verify!(s.appear() > 0.6); // OutCubic: most of the way at half time
    verify!(s.appear() < 1.0);
    verify!(settle(&mut s));
    compare!(s.appear(), 1.0);
    compare!(s.vis(), 1.0);
});

rdil_test!(FadeCard, the_same_moment_at_60_and_120_hz, {
    let fast = ScreenOptions { dt: 1.0 / 120.0, ..ScreenOptions::default() };
    let mut a: Screen<fade_card::FadeCard> = Screen::new();
    let mut b: Screen<fade_card::FadeCard> = Screen::with(fast);
    a.advance(250);
    b.advance(250);
    // The clock is real time, so the frame rate does not change where it is.
    verify!((a.appear() - b.appear()).abs() < 0.03);
});

rdil_test!(FadeCard, hiding_fades_out_in_250_ms, {
    let mut s: Screen<fade_card::FadeCard> = Screen::new();
    verify!(settle(&mut s));
    s.call_with(|k, cx, c| k.set_shown(cx, c, false));
    s.advance(120);
    verify!(s.vis() > 0.0);
    verify!(s.vis() < 1.0);
    s.advance(200);
    compare!(s.vis(), 0.0);
});

// ---- step 2: the spring ----

rdil_test!(SpringCard, overshoots_and_settles_open, {
    let mut s: Screen<spring_card::SpringCard> = Screen::new();
    verify!(settle(&mut s));
    s.tap_at(100.0, 40.0); // on the card
    verify!(s.open());
    let mut peak = 0.0f32;
    for _ in 0..240 {
        if s.at_rest() {
            break;
        }
        s.frame();
        peak = peak.max(s.t() as f32);
    }
    verify!(peak > 1.02); // damping 0.26 rings past the target
    verify!((s.t() - 1.0).abs() < 0.01);
});

rdil_test!(StateCard, opens_with_its_state, {
    let mut s: Screen<spring_card::StateCard> = Screen::new();
    verify!(settle(&mut s));
    s.tap_at(100.0, 40.0);
    verify!(s.state() == spring_card::StateCardState::open);
    verify!(settle(&mut s));
    s.tap_at(100.0, 40.0);
    verify!(s.state() == spring_card::StateCardState::base);
});

// ---- step 3: the swipe ----

rdil_test!(SwipeCard, a_short_slow_drag_springs_back, {
    let mut s: Screen<swipe_card::SwipeCard> = Screen::new();
    verify!(settle(&mut s));
    s.swipe_at(200.0, 150.0, 60.0, 0.0, 600); // 60 dp at 100 dp/s: neither far nor fast
    verify!(s.offset() > 20.0); // still out where the finger left it
    verify!(settle(&mut s));
    verify!(s.offset().abs() < 0.5);
    compare!(s.dismissed(), 0);
});

rdil_test!(SwipeCard, a_fast_flick_dismisses, {
    let mut s: Screen<swipe_card::SwipeCard> = Screen::new();
    verify!(settle(&mut s));
    // 16 dp a frame (960 dp/s), lifted 96 dp out: short of 35% of the card, so only the
    // speed can send it. Written out rather than swipe_at(), which lifts where its last
    // move was -- a sample standing still, which the velocity fit rightly reads as the
    // finger slowing down.
    s.press(1, 200.0, 150.0); // pointer 1, in dp
    for i in 1..=5 {
        s.pointer_move(1, 200.0 + 16.0 * i as f32, 150.0);
    }
    s.release(1, 200.0 + 96.0, 150.0);
    verify!(s.dismissed() == 0 && s.fling_to() > 0.0); // on its way out
    // ...and really going out: the throw animates to the flingTo the handler has just
    // written.
    s.advance(150);
    verify!(s.offset() > 0.5 * s.fling_to());
    verify!(settle(&mut s));
    compare!(s.dismissed(), 1);
    compare!(s.offset(), 0.0);
    compare!(s.enter(), 1.0); // the next card is up
});

rdil_test!(SwipeCard, a_long_slow_drag_dismisses_to_the_left, {
    let mut s: Screen<swipe_card::SwipeCard> = Screen::new();
    verify!(settle(&mut s));
    s.swipe_at(200.0, 150.0, -150.0, 0.0, 1500); // slow, but past 35% of the card
    verify!(s.fling_to() < 0.0);
    verify!(settle(&mut s));
    compare!(s.dismissed(), 1);
});

// ---- step 4: the page ----

rdil_test!(PageFlow, the_page_is_choreographed_by_the_stack, {
    let mut s: Screen<page_flow::PageFlow> = Screen::new();
    verify!(settle(&mut s));
    s.tap_at(100.0, 60.0); // the card on the list page
    verify!(s.entering());
    s.advance(100);
    verify!(s.k() > 0.0);
    verify!(s.k() < 1.0);
    verify!(settle(&mut s));
    compare!(s.k(), 1.0);
    verify!(!s.entering());
});

rdil_test_main!();
