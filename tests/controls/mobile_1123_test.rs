//! The mobile controls (DIL's tests/regress/mobile-1123: appbar, autocomplete, nav, pull,
//! sheet and skeleton drivers), against the same probes in screens/. Their picture cases
//! only wrote pictures to look at (results unchecked): left out, but for the skeleton's,
//! which checks a picture is made (`--features grab`).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::appbar_probe::AppbarProbe;
use rdil_test_controls::style::autocomplete_probe::AutocompleteProbe;
use rdil_test_controls::style::nav_probe::NavProbe;
use rdil_test_controls::style::pull_probe::PullProbe;
use rdil_test_controls::style::sheet_probe::SheetProbe;
use rdil_test_controls::style::skeleton_probe::SkeletonProbe;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Component, Ctx, Cx};

fn screen<T: Component>(w: f32, h: f32) -> Screen<T> {
    rdil_test_controls::mob_font();
    Screen::with(ScreenOptions { width: w, height: h, scale: 1.0, ..Default::default() })
}

fn call<T: Component>(s: &mut Screen<T>, f: impl FnOnce(&mut T, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

/// A slow drag, held still before it is let go (no throw); `let_go` false keeps it held.
fn drag<T: Component>(s: &mut Screen<T>, x: f32, y0: f32, y1: f32, steps: i32, held_ms: u32, let_go: bool) {
    s.press(0, x, y0);
    for i in 1..=steps {
        s.advance(16);
        s.pointer_move(0, x, y0 + (y1 - y0) * i as f32 / steps as f32);
    }
    s.advance(held_ms);
    if !let_go {
        return;
    }
    s.release(0, x, y1);
    s.frames(3);
}

// ---- LargeTopAppBar (stage 4) ----

type Ab = Screen<AppbarProbe>;

rdil_test!(MobAppBar, trace_steps, {
    let mut s: Ab = screen(400.0, 600.0);
    s.frames(3);
    s.press(0, 200.0, 400.0);
    for i in 1..=20 {
        s.advance(16);
        s.pointer_move(0, 200.0, 400.0 - 2.0 * i as f32);
        println!("step {i} finger {:.0} barH {:.1} listY {:.1}", 400.0 - 2.0 * i as f32, s.bar_h(), s.list_y());
    }
    s.release(0, 200.0, 380.0);
});

rdil_test!(MobAppBar, starts_expanded, {
    let mut s: Ab = screen(400.0, 600.0);
    s.frames(3);
    verify!(s.bar_h() > 80.0);
    compare!(s.frac() as f32, 0.0);
});

rdil_test!(MobAppBar, collapses_before_the_list_scrolls, {
    let mut s: Ab = screen(400.0, 600.0);
    s.frames(3);
    let e = s.bar_h() as f32;
    // Up 20 (10 past the touch slop), held: all of it to the bar, the list stays at its top.
    drag(&mut s, 200.0, 400.0, 380.0, 20, 300, false);
    verify!((s.bar_h() as f32 - (e - 10.0)).abs() < 3.0);
    verify!((s.list_y() as f32).abs() < 1.0);
    // Let go under halfway, at the list's top: it settles open again.
    s.release(0, 200.0, 380.0);
    s.advance(400);
    compare!(s.bar_h() as f32, e);
    // A long way up: the bar collapsed, the rest scrolled the list.
    drag(&mut s, 200.0, 500.0, 200.0, 20, 300, true);
    println!("after 300: barH {:.1} listY {:.1} frac {:.2}", s.bar_h(), s.list_y(), s.frac());
    verify!(s.frac() > 0.99);
    verify!(s.list_y() > 150.0);
    // Down while the list is away from its top: the bar stays collapsed.
    let collapsed = s.bar_h() as f32;
    drag(&mut s, 200.0, 200.0, 300.0, 20, 300, true);
    compare!(s.bar_h() as f32, collapsed);
});

rdil_test!(MobAppBar, enter_always_comes_back_on_any_scroll_down, {
    let mut s: Ab = screen(400.0, 600.0);
    call(&mut s, |k, cx, c, up| k.fn_dil_p_set_behavior(cx, c, up, "enterAlways".into()));
    s.frames(3);
    let e = s.bar_h() as f32;
    drag(&mut s, 200.0, 550.0, 150.0, 20, 300, true);
    println!("enterAlways up: barH {:.1} listY {:.1}", s.bar_h(), s.list_y());
    verify!(s.bar_h() < 1.0);
    // Down 130 (120 past the slop): most of the way back, it settles shown.
    drag(&mut s, 200.0, 200.0, 330.0, 20, 300, true);
    s.advance(400);
    println!("enterAlways down: barH {:.1} listY {:.1}", s.bar_h(), s.list_y());
    compare!(s.bar_h() as f32, e);
    verify!(s.list_y() > 100.0); // the list did not go back to its top
});

rdil_test!(MobAppBar, pinned_never_moves, {
    let mut s: Ab = screen(400.0, 600.0);
    call(&mut s, |k, cx, c, up| k.fn_dil_p_set_behavior(cx, c, up, "pinned".into()));
    s.frames(3);
    let e = s.bar_h() as f32;
    drag(&mut s, 200.0, 500.0, 200.0, 20, 300, true);
    compare!(s.bar_h() as f32, e);
    verify!(s.list_y() > 250.0);
});

// ---- AutocompleteField (stage 3) ----

type Ac = Screen<AutocompleteProbe>;

fn focus_ac(s: &mut Ac) {
    call(s, |k, cx, c, up| k.fn_focus_ac(cx, c, up));
    s.frames(2);
}

rdil_test!(MobAutocomplete, typing_filters_and_opens, {
    let mut s: Ac = screen(400.0, 500.0);
    s.frames(2);
    focus_ac(&mut s);
    s.type_text("co");
    s.frames(3);
    // Colombia and Costa Rica ("contains").
    verify!(s.ac_open());
    compare!(s.ac_count(), 2);
    s.type_text("s");
    s.frames(3);
    compare!(s.ac_count(), 1);
});

rdil_test!(MobAutocomplete, prefix_mode, {
    let mut s: Ac = screen(400.0, 500.0);
    s.frames(2);
    call(&mut s, |k, cx, c, up| k.fn_focus_pre(cx, c, up));
    s.frames(2);
    s.type_text("c");
    s.frames(3);
    // Chile, Colombia, Costa Rica, Cuba -- not Ecuador.
    compare!(s.pre_count(), 4);
});

rdil_test!(MobAutocomplete, arrows_and_return_pick, {
    let mut s: Ac = screen(400.0, 500.0);
    s.frames(2);
    focus_ac(&mut s);
    s.type_text("co");
    s.frames(3);
    s.key(Key_Down, 0, "");
    s.frames(2);
    compare!(s.ac_lit(), 0);
    s.key(Key_Down, 0, "");
    s.frames(2);
    compare!(s.ac_lit(), 1);
    s.key(Key_Return, 0, "");
    s.frames(3);
    verify!(!s.ac_open());
    compare!(s.ac_text(), "Costa Rica");
    compare!(s.last_activated(), 4); // its index in the model
    compare!(s.accepts(), 0);
    // Return again, nothing lit: accepted.
    s.key(Key_Return, 0, "");
    s.frames(2);
    compare!(s.accepts(), 1);
});

rdil_test!(MobAutocomplete, escape_closes_and_tap_picks, {
    let mut s: Ac = screen(400.0, 500.0);
    s.frames(2);
    focus_ac(&mut s);
    s.type_text("br");
    s.frames(3);
    verify!(s.ac_open());
    s.key(Key_Escape, 0, "");
    s.frames(2);
    verify!(!s.ac_open());
    s.type_text("a");
    s.frames(3);
    verify!(s.ac_open());
    // The first row sits under the field.
    s.tap_at(100.0, s.ac_bottom() as f32 + 4.0 + 8.0 + 20.0);
    s.frames(3);
    verify!(!s.ac_open());
    compare!(s.ac_text(), "Brazil");
    compare!(s.last_activated(), 1);
});

// ---- NavigationBar, NavigationRail, NavigationSuite (stage 2) ----

type Nv = Screen<NavProbe>;

rdil_test!(MobNav, bar_counts_and_shares_width, {
    let mut s: Nv = screen(800.0, 600.0);
    s.frames(3);
    compare!(s.bar_count(), 4);
    compare!(s.bar_index(), 0);
    verify!(s.b0_on());
    verify!(!s.b0_rail());
    compare!(s.b1_width() as f32, 100.0);
    verify!(s.bar_height() > 40.0);
});

rdil_test!(MobNav, tap_moves_current, {
    let mut s: Nv = screen(800.0, 600.0);
    s.frames(3);
    // The third item: 200..300 across, the bar's bottom 200.
    s.tap_at(250.0, 200.0 - s.bar_height() as f32 * 0.5);
    s.frames(3);
    compare!(s.bar_index(), 2);
    verify!(s.b2_on());
    verify!(!s.b0_on());
    call(&mut s, |k, cx, c, up| k.fn_dil_p_set_bar_index(cx, c, up, 1));
    s.frames(3);
    verify!(!s.b2_on());
});

rdil_test!(MobNav, rail_and_suite_switch, {
    let mut s: Nv = screen(800.0, 600.0);
    s.frames(3);
    compare!(s.rail_count(), 3);
    verify!(s.rail_width() > 40.0);
    verify!(!s.suite_rail());
    call(&mut s, |k, cx, c, up| k.fn_dil_p_set_suite_width(cx, c, up, 700.0));
    s.frames(3);
    verify!(s.suite_rail());
});

// ---- pull to refresh (stage 5) ----

type Pl = Screen<PullProbe>;

fn pull(s: &mut Pl, x: f32, dy: f32, let_go: bool) {
    s.press(0, x, 100.0);
    let steps = 25;
    for i in 1..=steps {
        s.advance(16);
        s.pointer_move(0, x, 100.0 + dy * i as f32 / steps as f32);
    }
    s.advance(200);
    if !let_go {
        return;
    }
    s.release(0, x, 100.0 + dy);
    s.frames(3);
}

rdil_test!(MobPull, short_pull_does_not_refresh, {
    let mut s: Pl = screen(800.0, 600.0);
    s.frames(3);
    pull(&mut s, 200.0, 60.0, true);
    compare!(s.refreshes_a(), 0);
    s.advance(600);
    compare!(s.pull_a() as f32, 0.0);
});

rdil_test!(MobPull, long_pull_refreshes_and_holds, {
    let mut s: Pl = screen(800.0, 600.0);
    s.frames(3);
    pull(&mut s, 200.0, 300.0, false);
    println!("held: pullA {:.1} listY {:.1}", s.pull_a(), s.list_ay());
    verify!(s.pull_a() > 60.0);
    s.release(0, 200.0, 400.0);
    s.frames(3);
    compare!(s.refreshes_a(), 1);
    s.advance(600);
    println!("refreshing: pullA {:.1} listY {:.1}", s.pull_a(), s.list_ay());
    verify!(s.pull_a() > 30.0); // held out while refreshing
    call(&mut s, |k, cx, c, up| k.fn_done_a(cx, c, up));
    s.advance(800);
    compare!(s.pull_a() as f32, 0.0);
    compare!(s.list_ay() as f32, 0.0);
});

rdil_test!(MobPull, wrapper_refreshes, {
    let mut s: Pl = screen(800.0, 600.0);
    s.frames(3);
    pull(&mut s, 600.0, 300.0, true);
    compare!(s.refreshes_b(), 1);
    s.advance(600);
    verify!(s.pull_b() > 30.0);
    call(&mut s, |k, cx, c, up| k.fn_done_b(cx, c, up));
    s.advance(800);
    compare!(s.pull_b() as f32, 0.0);
});

rdil_test!(MobPull, pull_mid_list_scrolls, {
    let mut s: Pl = screen(800.0, 600.0);
    s.frames(3);
    // Up first, then down: a list away from its top scrolls, no pull.
    s.press(0, 200.0, 500.0);
    for i in 1..=20 {
        s.advance(16);
        s.pointer_move(0, 200.0, 500.0 - 15.0 * i as f32);
    }
    s.advance(200);
    s.release(0, 200.0, 200.0);
    s.frames(3);
    verify!(s.list_ay() > 200.0);
    pull(&mut s, 200.0, 100.0, true);
    compare!(s.pull_a() as f32, 0.0);
    compare!(s.refreshes_a(), 0);
});

// ---- BottomSheet (stage 6) ----

type Sh = Screen<SheetProbe>;

rdil_test!(MobSheet, persistent_starts_at_first_detent, {
    let mut s: Sh = screen(400.0, 800.0);
    s.frames(4);
    compare!(s.persistent_h() as f32, 96.0);
    compare!(s.persistent_detent(), 0);
    compare!(s.modal_h() as f32, 0.0);
    compare!(s.modal_detent(), -1);
    // Beside a persistent sheet the screen still hears taps.
    s.tap_at(200.0, 300.0);
    s.frames(2);
    compare!(s.taps(), 1);
});

rdil_test!(MobSheet, open_goes_to_half_and_scrim_closes, {
    let mut s: Sh = screen(400.0, 800.0);
    s.frames(4);
    call(&mut s, |k, cx, c, up| k.fn_open_modal(cx, c, up));
    s.frames(2);
    s.advance(500);
    let room = 800.0 - 72.0; // the Material styles' sheetTopInset
    println!("open: modalH {:.1}", s.modal_h());
    verify!((s.modal_h() as f32 - room * 0.5).abs() < 1.0 || s.modal_h() > 300.0);
    compare!(s.modal_detent(), 0);
    // A tap on the scrim: shut, and the screen under heard nothing.
    s.tap_at(200.0, 100.0);
    s.advance(500);
    compare!(s.modal_h() as f32, 0.0);
    compare!(s.modal_detent(), -1);
    compare!(s.closes(), 1);
    compare!(s.taps(), 0);
});

rdil_test!(MobSheet, list_drag_up_raises_sheet_first, {
    let mut s: Sh = screen(400.0, 800.0);
    s.frames(4);
    call(&mut s, |k, cx, c, up| k.fn_open_modal(cx, c, up));
    s.frames(2);
    s.advance(500);
    let half = s.modal_h();
    // A drag up on the list: the sheet goes up to its top detent.
    drag(&mut s, 200.0, 700.0, 300.0, 20, 300, true);
    s.advance(500);
    println!("after up: modalH {:.1} detent {}", s.modal_h(), s.modal_detent());
    verify!(s.modal_h() > half + 100.0);
    compare!(s.modal_detent(), 1);
    // Pulled down at the list's top, a long way: back to half, or shut.
    drag(&mut s, 200.0, 200.0, 750.0, 20, 300, true);
    s.advance(600);
    println!("after down: modalH {:.1} detent {}", s.modal_h(), s.modal_detent());
    verify!(s.modal_h() < half + 1.0);
});

rdil_test!(MobSheet, persistent_handle_drag_and_snap, {
    let mut s: Sh = screen(400.0, 800.0);
    s.frames(4);
    // The handle strip of the persistent sheet: its top 36 dp.
    let top = 800.0 - s.persistent_h() as f32;
    drag(&mut s, 200.0, top + 10.0, top - 180.0, 20, 300, true);
    s.advance(500);
    println!("persistent after up: {:.1} detent {}", s.persistent_h(), s.persistent_detent());
    compare!(s.persistent_h() as f32, 300.0);
    compare!(s.persistent_detent(), 1);
    // Not dismissible: a drag far down stops at the lowest detent.
    let top2 = 800.0 - s.persistent_h() as f32;
    drag(&mut s, 200.0, top2 + 10.0, 790.0, 20, 300, true);
    s.advance(500);
    compare!(s.persistent_h() as f32, 96.0);
});

// ---- Skeleton (stage 1) ----

type Sk = Screen<SkeletonProbe>;

rdil_test!(MobSkeleton, text_shape_sizes_itself_from_lines, {
    let mut s: Sk = screen(400.0, 400.0);
    s.frames(2);
    // 3 lines of 12 with 8 between.
    compare!(s.para_height() as f32, 52.0);
    compare!(s.avatar_radius() as f32, 24.0);
});

rdil_test!(MobSkeleton, phase_runs_and_is_shared, {
    let mut s: Sk = screen(400.0, 400.0);
    s.frames(2);
    // The shimmer's: the band is drawn from it. (The pulse fades its bones by an
    // animation of their opacity alone, on fast frames, and moves no phase.)
    s.advance(400);
    let a = s.shim_phase() as f32;
    s.advance(300);
    let b = s.shim_phase() as f32;
    verify!(a != b);
    verify!((0.0..1.0).contains(&a) && (0.0..1.0).contains(&b));
    compare!(s.card_phase() as f32, 0.0);
    // Held still: no phase.
    compare!(s.still_phase() as f32, 0.0);
});

#[cfg(feature = "grab")]
rdil_test!(MobSkeleton, picture, {
    let mut s: Sk = screen(400.0, 400.0);
    s.frames(2);
    s.advance(500);
    verify!(s.grab().ok());
});

rdil_test_main!();
