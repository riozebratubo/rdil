//! Controls review 24 (2026-11-21, second pass) fixes: DIL's
//! tests/regress/controls-1121b/controls_1121b_dtest.cpp against
//! screens/controls-1121b-probe.dil. The probe holds Material You's own parts, so the suite
//! is that style's (`--no-default-features --features materialyou,tolerant`). Case 9 (the
//! loading table against the trigonometry) is rdil-ui's expressive unit test
//! `table_points_match_the_direct_formula`, where the table can be reached.
//!
//! The probe's wavy bar animates for good, so settle() never ends: the cases run a fixed 60
//! frames where they wait, as DIL's do.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::check_indicator::CheckIndicator;
use rdil_test_controls::style::controls_1121b_probe::Controls1121bProbe;
use rdil_test_controls::style::progress_track::ProgressTrack;
use rdil_test_controls::style::range_groove::RangeGroove;
use rdil_test_controls::style::slider_groove::SliderGroove;
use rdil_test_controls::style::switch::Switch;
use rdil_test_controls::style::switch_indicator::SwitchIndicator;
use rdil_ui::generated::NoUp;
use rdil_ui::{Ctx, Cx, ItemId};

type P = Controls1121bProbe;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 600.0, height: 600.0, scale: 1.0, ..Default::default() });
    s.frames(2);
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

/// The control whose root is `it`, as its own type.
fn with<C: 'static, R: Default>(s: &mut S, it: Option<ItemId>, f: impl FnOnce(&mut C, &mut Cx) -> R) -> R {
    let mut out = R::default();
    s.call_with(|_, cx, _| {
        if let Some(comp) = it.and_then(|i| cx.tree.component_of(i))
            && let Some(Some(v)) = comp.with(cx, |k, cx| k.as_any_mut().downcast_mut::<C>().map(|k| f(k, cx)))
        {
            out = v;
        }
    });
    out
}

/// Whether the part `pick` names inside the control at `sel` is shown.
fn part_shown<C: 'static>(s: &mut S, sel: &str, pick: fn(&C) -> ItemId) -> bool {
    let it = s.find(sel).item();
    with(s, it, |k: &mut C, cx| cx.tree.get(pick(k)).is_some_and(|n| n.visible))
}

// ---- 1. checkAll on an exclusive group --------------------------------------
rdil_test!(R24Group, check_all_keeps_an_exclusive_group_to_one, {
    let mut s = screen();
    compare!(s.ex_on(), 1);
    call(&mut s, |k, cx, c, up| k.fn_ex_check_all(cx, c, up));
    s.frames(2);
    compare!(s.ex_on(), 1);
    compare!(s.ex_state(), 1);
    call(&mut s, |k, cx, c, up| k.fn_ex_uncheck_all(cx, c, up));
    s.frames(2);
    compare!(s.ex_on(), 0);
    compare!(s.ex_state(), 0);
});

rdil_test!(R24Group, check_all_still_checks_a_group_that_is_not_exclusive, {
    let mut s = screen();
    compare!(s.inc_on(), 0);
    call(&mut s, |k, cx, c, up| k.fn_inc_check_all(cx, c, up));
    s.frames(2);
    compare!(s.inc_on(), 2);
});

// ---- 2. members that joined first ------------------------------------------
rdil_test!(R24Group, checked_before_the_group_was_built_leaves_the_last_on, {
    let s = screen();
    verify!(!s.late1_on());
    verify!(s.late2_on());
    compare!(s.late_state(), 1);
});

rdil_test!(R24Group, a_group_turned_exclusive_keeps_one, {
    let mut s = screen();
    compare!(s.turn_on(), 2);
    call(&mut s, |k, cx, c, up| k.fn_make_exclusive(cx, c, up));
    s.frames(2);
    compare!(s.turn_on(), 1);
    verify!(s.tu2_on());
});

// ---- 3. the switch springs past both ends -------------------------------------
rdil_test!(R24Switch, the_spring_overshoots_turning_off_as_well_as_on, {
    let mut s = screen();
    s.frames(58);
    let art = s.find("#swArt").item();
    let (inset, track) = with(&mut s, art, |k: &mut SwitchIndicator, _| (k.end_inset(), k.track_w()));
    let far = track - inset;
    let cx_now = |s: &mut S| with(s, art, |k: &mut SwitchIndicator, _| k.cx());
    verify!((cx_now(&mut s) - far).abs() < 0.01);
    let (mut lo, mut hi) = (1e9f64, -1e9f64);
    call(&mut s, |k, cx, c, up| k.fn_sw_toggle(cx, c, up)); // off
    for _ in 0..30 {
        s.frames(1);
        lo = lo.min(cx_now(&mut s));
    }
    println!("  off: lowest cx {lo:.3}, rest {inset:.3}");
    verify!(lo < inset - 0.3);
    verify!(lo > inset - 0.1 * (far - inset) - 0.01); // within the clamp
    verify!((cx_now(&mut s) - inset).abs() < 0.01); // and it settles
    call(&mut s, |k, cx, c, up| k.fn_sw_toggle(cx, c, up)); // on
    for _ in 0..30 {
        s.frames(1);
        hi = hi.max(cx_now(&mut s));
    }
    println!("  on: highest cx {hi:.3}, rest {far:.3}");
    verify!(hi > far + 0.3);
});

// ---- 7. the Switch hands its mirroring to the art ---------------------------
rdil_test!(R24Switch, mirrored_reaches_the_art, {
    let mut s = screen();
    let mirrored = |s: &mut S, sel: &str| {
        let sw = s.find(sel).item();
        let art = with(s, sw, |k: &mut Switch, _| Some(k.indicator_art()));
        with(s, art, |k: &mut SwitchIndicator, _| k.mirrored())
    };
    verify!(mirrored(&mut s, "#swMirror"));
    verify!(!mirrored(&mut s, "#swPlain"));
});

// ---- 4. a wavy bar at a low value shows its stub -------------------------------
rdil_test!(R24Progress, wavy_low_value_draws_the_flat_stub, {
    let mut s = screen();
    // 1 % of 300 = 3 dp: under the 4 dp bar, too short to wave.
    verify!(part_shown::<ProgressTrack>(&mut s, "#wavyArt", |k| k.flat_fill()));
    s.call_with(|k, cx, c| k.fn_dil_p_set_pv(cx, c, &mut NoUp, 0.5));
    s.frames(2);
    verify!(!part_shown::<ProgressTrack>(&mut s, "#wavyArt", |k| k.flat_fill()));
    s.call_with(|k, cx, c| k.fn_dil_p_set_pv(cx, c, &mut NoUp, 0.0));
    s.frames(2);
    verify!(!part_shown::<ProgressTrack>(&mut s, "#wavyArt", |k| k.flat_fill()));
});

// ---- 5. slider ends while held ------------------------------------------------
rdil_test!(R24Slider, no_sliver_at_either_end_while_held, {
    let mut s: S = Screen::with(ScreenOptions { width: 600.0, height: 600.0, scale: 1.0, ..Default::default() });
    s.call_with(|k, cx, c| k.fn_dil_p_set_held(cx, c, &mut NoUp, true));
    s.frames(60);
    verify!(!part_shown::<SliderGroove>(&mut s, "#sg", |k| k.active_bar())); // value 0, held
    verify!(!part_shown::<RangeGroove>(&mut s, "#rg", |k| k.before_bar())); // first at 0, held
    verify!(!part_shown::<RangeGroove>(&mut s, "#rg", |k| k.after_bar())); // second at 1, held
    s.call_with(|k, cx, c| k.fn_dil_p_set_sp(cx, c, &mut NoUp, 1.0));
    s.frames(60);
    verify!(!part_shown::<SliderGroove>(&mut s, "#sg", |k| k.rest_bar())); // value 1, held
    verify!(part_shown::<SliderGroove>(&mut s, "#sg", |k| k.active_bar()));
    s.call_with(|k, cx, c| {
        k.fn_dil_p_set_sp(cx, c, &mut NoUp, 0.5);
        k.fn_dil_p_set_range(cx, c, &mut NoUp, 0.25, 0.75);
    });
    s.frames(60);
    verify!(part_shown::<SliderGroove>(&mut s, "#sg", |k| k.active_bar()));
    verify!(part_shown::<SliderGroove>(&mut s, "#sg", |k| k.rest_bar()));
    verify!(part_shown::<RangeGroove>(&mut s, "#rg", |k| k.before_bar()));
    verify!(part_shown::<RangeGroove>(&mut s, "#rg", |k| k.after_bar()));
});

// ---- 6. the check box fades out ------------------------------------------------
rdil_test!(R24CheckBox, unchecking_fades_the_fill_out, {
    let mut s = screen();
    s.frames(58);
    verify!(part_shown::<CheckIndicator>(&mut s, "#cbArt", |k| k.fill_box()));
    call(&mut s, |k, cx, c, up| k.fn_cb_toggle(cx, c, up)); // off: call() runs a few frames
    verify!(part_shown::<CheckIndicator>(&mut s, "#cbArt", |k| k.fill_box())); // still fading
    s.frames(60);
    verify!(!part_shown::<CheckIndicator>(&mut s, "#cbArt", |k| k.fill_box()));
    call(&mut s, |k, cx, c, up| k.fn_cb_toggle(cx, c, up)); // on again
    s.frames(60);
    verify!(part_shown::<CheckIndicator>(&mut s, "#cbArt", |k| k.fill_box()));
});

rdil_test_main!();
