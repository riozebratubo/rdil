//! Controls review PASS 18 (2026-10-21), logic and edge cases: DIL's
//! tests/regress/controls-1021/controls_1021_dtest.cpp against screens/controls-1021-probe.dil.
//! The toast announcement case needs the accessibility build (`--features a11y`).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1021_probe::ControlsProbe1021;
use rdil_test_controls::style::text_field::TextField;
use rdil_test_controls::style::theme::Theme as T;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{toast, Ctx, Cx};

type P = ControlsProbe1021;
type S = Screen<P>;

fn screen_at(hz: f32) -> S {
    // The style's start-up (DIL's static initializers: the toast look) as an app's runs it.
    let opts = ScreenOptions { width: 420.0, height: 700.0, scale: 1.0, dt: 1.0 / hz, ..Default::default() };
    let mut s: S = Screen::with_setup(opts, rdil_test_controls::style::dil_init_modules);
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn screen() -> S {
    screen_at(60.0)
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

// RangeSlider keeps a value written while it loads, so a declaration's order is moot.
rdil_test!(ControlsPass18, range_slider_keeps_declared_values_whatever_their_order, {
    let s = screen();
    expect2!((s.rng1_first() - 20.0).abs() < 0.001 && (s.rng1_second() - 80.0).abs() < 0.001, format!("RangeSlider {{ to: 100; first.value: 20; second.value: 80 }} starts at {}..{}; want 20..80", s.rng1_first(), s.rng1_second()));
    expect2!((s.rng2_first() - 20.0).abs() < 0.001 && (s.rng2_second() - 80.0).abs() < 0.001, format!("RangeSlider {{ first.value: 20; second.value: 80; to: 100 }} starts at {}..{}; want 20..80", s.rng2_first(), s.rng2_second()));
});

// A 12-hour picker's box holds what it draws: the dial is centred and PM ends inside it.
rdil_test!(ControlsPass18, twelve_hour_time_picker_is_as_wide_as_its_header, {
    let mut s = screen();
    let (tp, twelve, pm) = (s.rect("#tp"), s.rect("text:'12'"), s.rect("text:'PM'"));
    let dial_mid = twelve.x + twelve.w * 0.5;
    expect2!((dial_mid - (tp.x + tp.w * 0.5)).abs() <= 1.0, format!("the dial is centred at x {dial_mid} in a picker {tp:?} (middle {})", tp.x + tp.w * 0.5));
    expect2!(pm.x + pm.w <= tp.x + tp.w + 0.5, format!("the PM label ends at x {}, past the picker's right edge {} (picker {tp:?})", pm.x + pm.w, tp.x + tp.w));
});

// `edited` is said when the time changes, not per pointer move over the same minute.
rdil_test!(ControlsPass18, time_picker_says_edited_once_per_change_not_per_move, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_tp_minutes(cx, c, up));
    expect2!(s.tp_mode() == "minute", "the picker is in minute mode");
    // The minute dial's "15" sits outerR (98) right of the centre.
    let fifteen = s.rect("text:'15'");
    let (dcx, dcy) = (fifteen.x + fifteen.w * 0.5 - 98.0, fifteen.y + fifteen.h * 0.5);
    let (x, y) = (dcx, dcy - 80.0);
    s.press(1, x, y);
    for i in 0..6 {
        s.pointer_move(1, x + if i & 1 == 1 { 1.0 } else { -1.0 }, y);
    }
    s.release(1, x, y);
    s.frames(3);
    expect2!(s.tp_minute() == 0, format!("the minute stayed 0 (got {})", s.tp_minute()));
    expect2!(s.tp_edits() == 0, format!("edited was said {} times for one press that never left minute 0", s.tp_edits()));
    s.press(1, x, y);
    s.pointer_move(1, dcx + 60.0, dcy - 60.0);
    s.pointer_move(1, dcx + 98.0, dcy);
    s.release(1, dcx + 98.0, dcy);
    s.frames(3);
    expect2!(s.tp_minute() == 15, format!("a drag to 3 o'clock picked minute {}", s.tp_minute()));
    expect2!(s.tp_edits() >= 2, format!("...and said edited {} times in all", s.tp_edits()));
});

// A 1000 ms DelayButton held 1100 ms has activated, whatever the refresh rate.
fn delay_button_at(hz: f32) {
    let mut s = screen_at(hz);
    let r = s.rect("#dly");
    s.press(1, r.x + r.w * 0.5, r.y + r.h * 0.5);
    s.advance(1100);
    let p = s.dly_progress();
    s.release(1, r.x + r.w * 0.5, r.y + r.h * 0.5);
    expect2!(s.dly_acts() == 1, format!("at {hz} Hz a 1000 ms DelayButton held 1100 ms reached progress {p} and activated {} times", s.dly_acts()));
}

rdil_test!(ControlsPass18, delay_button_activates_on_time_at_60hz, { delay_button_at(60.0) });
rdil_test!(ControlsPass18, delay_button_activates_on_time_at_90hz, { delay_button_at(90.0) });
rdil_test!(ControlsPass18, delay_button_activates_on_time_at_30hz, { delay_button_at(30.0) });

// SplitView { orientation: Dil.Vertical } stacks its panes.
rdil_test!(ControlsPass18, split_view_takes_orientation, {
    let s = screen();
    expect2!(!s.spv_horizontal(), "SplitView { orientation: Dil.Vertical } lays its panes out horizontally");
});

// ---- the fixes' own checks (2026-10-21) ---------------------------------------------

// RangeSlider.setValues(): 20..80 to 85..95 in one call.
rdil_test!(ControlsPass18Fixes, range_slider_set_values_moves_a_whole_range, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_rng_move(cx, c, up));
    expect2!((s.rng1_first() - 85.0).abs() < 0.001 && (s.rng1_second() - 95.0).abs() < 0.001, format!("setValues(85, 95) on 20..80 gave {}..{}", s.rng1_first(), s.rng1_second()));
});

// from: 10; to: 0 -- Right moves the handle right: the value goes down a step.
rdil_test!(ControlsPass18Fixes, inverted_slider_right_key_moves_the_handle_right, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_inv_focus(cx, c, up));
    s.key(Key_Right, 0, "");
    s.frames(2);
    expect2!((s.inv_value() - 4.0).abs() < 0.001, format!("Right on Slider {{ from: 10; to: 0; value: 5 }} gave {}; want 4 (handle right)", s.inv_value()));
});

// SpinBox default: an integer validator.
rdil_test!(ControlsPass18Fixes, spin_box_default_validator_takes_whole_numbers, {
    let mut s = screen();
    s.tap("#spn");
    s.key(Key_End, 0, "");
    s.type_text("7");
    s.key(Key_Return, 0, "");
    s.frames(3);
    expect2!(s.spn_value() == 57, format!("typing \"7\" after 5 and Return gave {}; want 57 (typing reaches it)", s.spn_value()));
    s.tap("#spn");
    s.key(Key_End, 0, "");
    s.key(Key_Backspace, 0, "");
    s.type_text(".7");
    s.key(Key_Return, 0, "");
    s.frames(3);
    expect2!(s.spn_value() == 57, format!("typing \".7\" after 5 and Return gave {}; want 57", s.spn_value()));
});

// font.capitalization is how the text is drawn: displayText stays the typed "abc".
rdil_test!(ControlsPass18Fixes, text_field_capitalization_keeps_display_text, {
    let mut s = screen();
    let it = s.find("#upper").item();
    let mut shown = String::new();
    s.call_with(|_, cx, c| {
        if let Some(comp) = it.and_then(|i| cx.tree.component_of(i))
            && let Some(Some(v)) = comp.with(cx, |k, cx| k.as_any_mut().downcast_mut::<TextField>().map(|k| k.display_text(cx, c)))
        {
            shown = v;
        }
    });
    expect2!(shown == "abc", format!("displayText of \"abc\" shown AllUppercase is \"{shown}\"; expected the typed text"));
});

// Toast.show() draws in the style's look.
rdil_test!(ControlsPass18Fixes, runtime_toast_takes_the_style_look, {
    let mut s = screen();
    let cx = s.cx();
    let l = toast::look(cx);
    expect2!(l.fill == T::toast_color(cx).v, format!("the runtime toast's fill is {:08x}; Theme.toastColor is {:08x}", l.fill, T::toast_color(cx).v));
    expect2!(l.ink == T::toast_text_color(cx).v, "the runtime toast's ink is the style's");
    expect2!(
        (l.radius - T::toast_radius(cx) as f32).abs() < 0.01 && (l.min_h - T::toast_min_height(cx) as f32).abs() < 0.01 && (l.bottom - T::toast_margin(cx) as f32).abs() < 0.01,
        "the runtime toast's radius, height and margin are the style's"
    );
});

// A ToastManager's toast and a Toast.show() toast are each said once to a screen reader.
#[cfg(feature = "a11y")]
rdil_test!(ControlsPass18Fixes, toasts_are_announced_once, {
    use rdil_ui::a11y::{A11yTree, Change};
    use rdil_ui::popup::overlay::a11y_layers;
    fn rebuild(s: &mut S, t: &mut A11yTree) -> (bool, Change) {
        let root = s.root();
        let cx = s.cx();
        let layers = a11y_layers(cx, root);
        t.rebuild(&mut cx.tree, root, &layers)
    }
    let mut s = screen();
    let mut t = A11yTree::default();
    rebuild(&mut s, &mut t);
    call(&mut s, |k, cx, c, up| k.fn_tm_show(cx, c, up));
    s.frames(3);
    let (_, ch) = rebuild(&mut s, &mut t);
    expect2!(ch.announce == "Saved", format!("a ToastManager toast announced \"{}\"; want \"Saved\"", ch.announce));
    s.frames(3);
    let (_, ch) = rebuild(&mut s, &mut t);
    expect2!(ch.announce.is_empty(), format!("said again while it stays: \"{}\"", ch.announce));
    toast::show(s.cx(), "Copied", 0);
    s.frames(3);
    let (pushed, ch) = rebuild(&mut s, &mut t);
    expect2!(ch.announce.contains("Copied"), format!("a Toast.show() toast announced \"{}\"; want \"Copied\"", ch.announce));
    expect2!(pushed, "a toast to say counts as a change, so a host pushes it");
    toast::cancel_all(s.cx());
});

rdil_test_main!();
