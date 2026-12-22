//! DIL's tests/controls-core/split-probe.cpp and swipe-probe.cpp, which print and assert
//! nothing (run through screen-test.ps1): here, what they printed on 2026-12-09 is what is
//! checked, against screens/split-probe.dil and screens/swipe-probe.dil. Raw frames of
//! 16 ms in a region the screen's size, scale 1, as theirs.
//!
//! (gallery-probe imports ui/controls_gallery.dil, which no longer exists: dead in DIL too,
//! not ported.)

#[path = "support.rs"]
mod support;

use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::split_probe::SplitProbe;
use rdil_test_controls::style::swipe_probe::SwipeProbe;
use support::*;

// The handle between the panes dragged 60 dp to the right: the left pane grows by 60,
// the right one gives it up. DIL: left 120 / right 272, the handle at 120 (8 wide, the
// height of the view), after 180 / 212.
rdil_test!(SplitProbe, handle_drag_moves_the_split, {
    let mut s = screen::<SplitProbe>(200.0);
    s.frames(20);
    compare!(num(&mut s, "#view", "count"), 2.0);
    let (l, r) = (s.rect("#left"), s.rect("#right"));
    println!("left.w={:.1} right.w={:.1}", l.w, r.w);
    compare!(l.w, 120.0);
    compare!(r.w, 272.0);
    // the view's second child holds the handles; its first is the one handle
    let view = item(&mut s, "#view");
    let grip = kids(s.cx(), view, &[1, 0]);
    verify!(grip.is_some());
    let g = frame_of(s.cx(), grip);
    println!("handle x={:.1} w={:.1} h={:.1} y={:.1}", g.x, g.w, g.h, g.y);
    compare!(g.x, 120.0);
    compare!(g.w, 8.0);
    compare!(g.h, 200.0);
    let (hx, hy) = (g.x + g.w * 0.5, g.y + g.h * 0.5);
    s.press(1, hx, hy);
    s.frames(1);
    for i in 1..=8 {
        s.pointer_move(1, hx + 60.0 * i as f32 / 8.0, hy);
    }
    s.release(1, hx + 60.0, hy);
    s.frames(3);
    let (l, r) = (s.rect("#left"), s.rect("#right"));
    println!("after left.w={:.1} right.w={:.1}", l.w, r.w);
    compare!(l.w, 180.0);
    compare!(r.w, 212.0);
});

// A finger from x 380 to 40 across the first page, let go: the next page, settled.
rdil_test!(SwipeProbe, swipe_turns_one_page, {
    let mut s = screen::<SwipeProbe>(160.0);
    s.frames(6);
    compare!(num(&mut s, "#view", "count"), 3.0);
    compare!(num(&mut s, "#view", "position"), 0.0);
    s.press(1, 380.0, 80.0);
    s.frames(1);
    for i in 1..=8 {
        s.pointer_move(1, 380.0 + (40.0 - 380.0) * i as f32 / 8.0, 80.0);
    }
    s.release(1, 40.0, 80.0);
    s.frames(39);
    let (at, pos) = (num(&mut s, "#view", "currentIndex"), num(&mut s, "#view", "position"));
    println!("after: currentIndex={at} position={pos:.2}");
    compare!(at, 1.0);
    compare!(pos, 1.0);
});

rdil_test_main!();
