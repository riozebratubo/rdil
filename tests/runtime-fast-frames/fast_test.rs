//! Fast frames (rdil_ui::fast): a fast frame rewrites last frame's draw list where fast
//! animations moved things; this checks it comes out as a full frame would, and that it
//! refuses what it cannot draw. DIL's tests/runtime-fast-frames/fast_dtest.cpp, against
//! fast-test.dil. The frames are drawn as a host draws its screen (rdil_test's Screen:
//! begin_drawn_frame, and `fast_frame()` / `host_for()` for the fast ones).
//!
//! Not ported here, with why (TEST_PARITY.md has them too):
//! - `a_fast_frame_knows_its_damage`, `a_stack_slide_moves_in_fast_frames`: the damage
//!   tracker's own pairing with a host's partial redraw, which the Windows host's runs
//!   check;
//! - `another_list_in_between_refuses`, `a_popup_frame_keeps_the_screens_list`,
//!   `a_target_drawn_in_a_popup_refuses`, and FastTextures: a host's popup windows drawing
//!   their own lists, which Screen has no stand-in for;
//! - `a_hidden_target...`'s and `a_target_outside...`'s "asks for no more frames": a fast
//!   frame here leaves the context's last note as it was, so that half is read from the
//!   counters (unseen) alone;
//! - the three Timer cases that drive a Timer by hand: rdil_ui's timer.rs unit tests
//!   (a_timer_started_between_frames..., a_repeating_timer_keeps_its_beat...,
//!   triggered_on_start_is_not_taken_from_inside_itself).
//!
//! Found porting it (R18): a host drew fast frames past a Timer's deadline -- Cx folded
//! "the next frame" and "at T" into one note -- so a Timer or an animation's delay never
//! came due while a spinner turned. Cx::frame_due_in keeps the dated one (DIL's
//! FrameWants `at`); the hosts and Screen::host_for draw a full frame once it is due.

use rdil_render::draw::DrawVert;
use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_runtime_fast_frames::fast_test::FastTest;

type S = Screen<FastTest>;

fn screen(setup: impl FnOnce(&mut FastTest, &mut rdil_ui::Cx, &rdil_ui::Ctx)) -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 400.0, height: 400.0, scale: 1.0, dt: 0.016, ..Default::default() });
    s.between(setup);
    s
}

/// Full frames until only fast animations ask for the next. False if that never happens.
fn settle(s: &mut S) -> bool {
    for _ in 0..30 {
        s.frame();
        if s.cx().fast_only() {
            return true;
        }
    }
    false
}

fn verts(s: &S) -> Vec<DrawVert> {
    s.draw_list().vertices().to_vec()
}

/// The same drawing, to what a fast frame's arithmetic leaves: positions to a sixteenth of
/// a pixel, colours to two steps a channel.
fn differs(a: &[DrawVert], b: &[DrawVert]) -> String {
    if a.len() != b.len() {
        return format!("{} vertices against {}", a.len(), b.len());
    }
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        let col = (0..4).all(|k| ((x.col >> (8 * k)) & 0xFF).abs_diff((y.col >> (8 * k)) & 0xFF) <= 2);
        if (x.pos.x - y.pos.x).abs() > 1.0 / 16.0 || (x.pos.y - y.pos.y).abs() > 1.0 / 16.0 || x.uv.x != y.uv.x || x.uv.y != y.uv.y || !col {
            return format!("vertex {i}: fast ({:.3},{:.3} {:08x}) full ({:.3},{:.3} {:08x})", x.pos.x, x.pos.y, x.col, y.pos.x, y.pos.y, y.col);
        }
    }
    String::new()
}

/// Fast frames, then a full frame that moves nothing (dt 0): the two lists must be the
/// same drawing.
fn same_as_full(s: &mut S, n: usize, what: &str) {
    for i in 0..n {
        expect2!(s.fast_frame(), format!("{what}: fast frame {i} drawn"));
        expect2!(s.cx().fast_only(), format!("{what}: a fast frame asks for another"));
    }
    let drawn = verts(s);
    s.frame_dt(0.0);
    let d = differs(&drawn, &verts(s));
    expect2!(d.is_empty(), format!("{what}: the fast frames drew what a full frame draws: {d}"));
}

rdil_test!(Fast, turning_is_drawn_as_a_full_frame_would, {
    let mut s = screen(|_, _, _| {});
    expect2!(settle(&mut s), "only the turning box asks for frames");
    let before = s.cx().tree.fast_counters();
    same_as_full(&mut s, 1, "one frame");
    s.frame();
    same_as_full(&mut s, 12, "twelve frames");
    expect2!(s.cx().tree.fast_counters().drawn - before.drawn == 13, "thirteen fast frames counted");
});

rdil_test!(Fast, fading_is_drawn_as_a_full_frame_would, {
    let mut s = screen(|p, cx, c| {
        p.set_spinning(cx, c, false);
        p.set_fading(cx, c, true);
    });
    s.frames(2);
    same_as_full(&mut s, 10, "fading");
});

rdil_test!(Fast, a_layer_refuses, {
    let mut s = screen(|p, cx, c| p.set_layered(cx, c, true));
    s.frames(2);
    expect2!(!s.fast_frame(), "a box drawn through its own layer is not rewritten");
});

rdil_test!(Fast, a_hidden_target_draws_nothing_new, {
    let mut s = screen(|p, cx, c| p.set_hidden(cx, c, true));
    s.frames(2);
    let was = verts(&s);
    let before = s.cx().tree.fast_counters();
    expect2!(s.fast_frame(), "nothing on screen to rewrite: a fast frame all the same");
    expect2!(differs(&was, &verts(&s)).is_empty(), "and the list is as it was");
    expect2!(s.cx().tree.fast_counters().unseen - before.unseen == 1, "counted as unseen");
});

rdil_test!(Fast, a_target_outside_its_clip_is_unseen, {
    let mut s = screen(|p, cx, c| {
        p.set_spinning(cx, c, false);
        p.set_far_spin(cx, c, true);
    });
    expect2!(settle(&mut s), "only the clipped spinner asks for frames");
    let before = s.cx().tree.fast_counters();
    expect2!(s.fast_frame(), "a fast frame");
    expect2!(s.cx().tree.fast_counters().unseen - before.unseen == 1, "counted as unseen");
});

rdil_test!(Fast, an_animation_about_to_end_refuses, {
    let mut s = screen(|p, cx, c| {
        p.set_spinning(cx, c, false);
        p.set_finite(cx, c, true);
    });
    s.frame(); // starts it
    s.frame(); // first step
    // 40 ms long: a fast frame of 16 ms is fine while more than 16 ms are left.
    let mut drawn = 0;
    while drawn < 10 && s.fast_frame() {
        drawn += 1;
    }
    expect2!((1..3).contains(&drawn), format!("fast frames until the step that would end it ({drawn})"));
    s.frames(2); // the component ends it, and says so
    expect2!(!s.cx().fast_only(), "ended: no fast animation asks any more");
});

rdil_test!(Fast, switched_off, {
    let mut s = screen(|_, _, _| {});
    s.cx().tree.set_fast_frames(false);
    s.frames(2);
    expect2!(!s.fast_frame(), "fast frames off (DIL_NO_FAST): every frame a full one");
    s.cx().tree.set_fast_frames(true);
    s.frame();
    expect2!(s.fast_frame(), "and back on");
});

rdil_test!(Fast, a_growing_scale_is_drawn_again_before_it_coarsens, {
    let mut s = screen(|p, cx, c| {
        p.set_spinning(cx, c, false);
        p.set_growing(cx, c, true);
    });
    s.frames(2);
    // A circle tessellated as a dot and stretched to its size shows corners: a fast frame
    // that would grow it past 15% leaves it, and the next frame is a full one.
    let (mut fast_n, mut full_n) = (0, 0);
    for _ in 0..70 {
        if s.fast_frame() {
            fast_n += 1;
        } else {
            s.frame();
            full_n += 1;
        }
    }
    expect2!(fast_n >= 3, format!("fast frames while it grows a little ({fast_n})"));
    expect2!(full_n >= 5, format!("full frames whenever it has grown a lot ({full_n})"));
});

// A Timer counts on the frame clock (2026-10-24): fast frames tick nothing, and the full
// frame after a run of them has a dt of one frame, so a Timer that added up dt ran seconds
// late while a spinner turned.
rdil_test!(Fast, a_timer_keeps_time_through_fast_frames, {
    let mut s = screen(|_, _, _| {});
    expect2!(settle(&mut s), "only the turning box asks for frames");
    s.between(|p, cx, c| p.set_timing(cx, c, true));
    let (fasts, _) = s.host_for(440);
    expect2!(fasts > 10, format!("fast frames drawn while it waits ({fasts})"));
    let mut fired = 0;
    s.between(|p, _, _| fired = p.fired());
    expect2!(fired == 0, "not before its 500 ms");
    s.host_for(120);
    s.between(|p, _, _| fired = p.fired());
    expect2!(fired == 1, format!("fired by 560 ms, fast frames and all ({fired})"));
});

// The same for an animation's delay, which sleeps until it runs out.
rdil_test!(Fast, an_animation_delay_keeps_time_through_fast_frames, {
    let mut s = screen(|_, _, _| {});
    expect2!(settle(&mut s), "only the turning box asks for frames");
    let x0 = s.rect("#late").x;
    s.between(|p, cx, c| p.set_late_x(cx, c, 100.0));
    let (fasts, _) = s.host_for(440);
    expect2!(fasts > 10, format!("fast frames drawn while it waits ({fasts})"));
    expect2!(s.rect("#late").x == x0, "still during its 500 ms delay");
    s.host_for(260);
    let moved = s.rect("#late").x - x0;
    expect2!((moved - 100.0).abs() < 0.5, format!("moved all the way by 700 ms (delay 500 + 100), fast frames and all ({moved})"));
});

// A Timer restarted from its own handler counts from the frame it fired in: 100 ms at
// 16 ms frames is 7 frames a round, so 10 rounds in 70 frames.
rdil_test!(Fast, a_timer_restarted_from_its_handler_keeps_its_period, {
    let mut s = screen(|p, cx, c| {
        p.set_spinning(cx, c, false);
        p.set_chain(cx, c, true);
    });
    s.frame(); // turns it on: the count starts here
    s.frames(70);
    let mut n = 0;
    s.between(|p, _, _| n = p.chained());
    expect2!(n == 10, format!("ten rounds of 7 frames in 70 ({n})"));
});

rdil_test_main!();
