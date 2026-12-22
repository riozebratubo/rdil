//! Controls review PASS 4 (2026-10-06): DIL's tests/regress/controls-1006/controls_1006_dtest.cpp
//! against screens/controls-1006-probe.dil (each check states the expected behaviour), and
//! rtl_look_dtest.cpp's two pictures of screens/rtl-look.dil (left to right and right to
//! left; no goldens: here a check that both grab, `--features grab`).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1006_probe::ControlsProbe1006;
use rdil_ui::generated::NoUp;
use rdil_ui::keys::*;
use rdil_ui::{Ctx, Cx, Rect};

type P = ControlsProbe1006;
type S = Screen<P>;

fn opts(h: f32) -> ScreenOptions {
    ScreenOptions { width: 420.0, height: h, scale: 1.0, ..Default::default() } // px == dp
}

fn screen() -> S {
    let mut s: S = Screen::with(opts(900.0));
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn cx_(r: Rect) -> f32 {
    r.x + r.w * 0.5
}

fn cy_(r: Rect) -> f32 {
    r.y + r.h * 0.5
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

fn settles(s: &mut S, what: &str) {
    expect2!(s.settle(2000), what);
}

/// The language for one test, and the one before it back afterwards.
struct Language(String);
impl Language {
    fn set(code: &str) -> Language {
        let was = rdil_text::i18n::current_language();
        rdil_text::i18n::set_language(code);
        Language(was)
    }
}
impl Drop for Language {
    fn drop(&mut self) {
        rdil_text::i18n::set_language(&self.0);
    }
}

// AbstractButton::nextCheckState: a checked button in an exclusive ButtonGroup is not
// unchecked by its own tap.
rdil_test!(ControlsPass4, exclusive_group_keeps_its_checked_checkbox, {
    let mut s = screen();
    expect2!(s.a_on() && !s.b_on(), "A starts checked");
    s.tap("#cbA");
    settles(&mut s, "the tap settles");
    expect2!(s.a_on(), "A is still checked: the exclusive group keeps one on");
});

rdil_test!(ControlsPass4, auto_exclusive_button_stays_checked, {
    let mut s = screen();
    expect2!(s.t_a_on(), "one starts checked");
    s.tap("#tbA");
    settles(&mut s, "the tap settles");
    expect2!(s.t_a_on(), "one is still checked: autoExclusive keeps one on");
});

// A checkable MenuItem in a trailing-check style: tapped once, then unchecked by the app;
// the next tap must check it.
rdil_test!(ControlsPass4, menu_check_follows_programmatic_uncheck, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_chk_open(cx, c, up));
    settles(&mut s, "the menu opens");
    s.tap("#chkItem");
    settles(&mut s, "the tap settles");
    expect2!(s.chk_on(), "the first tap checked it");
    call(&mut s, |k, cx, c, up| k.fn_chk_reset(cx, c, up));
    settles(&mut s, "the reset settles");
    expect2!(!s.chk_on(), "the app unchecked it");
    call(&mut s, |k, cx, c, up| k.fn_chk_open(cx, c, up));
    settles(&mut s, "the menu opens again");
    s.tap("#chkItem");
    settles(&mut s, "the second tap settles");
    expect2!(s.chk_on(), "the second tap checked it again");
});

// Picking an item closes the item's own menu, whatever its closePolicy, and nothing else.
rdil_test!(ControlsPass4, menu_item_closes_its_own_menu, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_pol_open(cx, c, up));
    settles(&mut s, "both open");
    expect2!(s.under_up() && s.pol_up(), "the dialog and the menu are up");
    s.tap("#polItem");
    settles(&mut s, "the pick settles");
    expect_compare!(s.pol_picked(), 1);
    expect2!(!s.pol_up(), "the menu closed");
    expect2!(s.under_up(), "the dialog under it stayed up");
});

// A revealed swipe.right is pressable, as SwipeDelegate's is.
rdil_test!(ControlsPass4, swipe_side_takes_its_taps, {
    let mut s = screen();
    let r = s.rect("#sd");
    s.swipe_at(cx_(r), cy_(r), -200.0, 0.0, 250);
    settles(&mut s, "the swipe settles");
    expect2!((s.row_pos() as f32 + 1.0).abs() < 0.01, "the row opened");
    s.tap("#delBtn");
    settles(&mut s, "the tap settles");
    expect_compare!(s.del_hits(), 1);
});

// Escape on a Dialog is reject().
rdil_test!(ControlsPass4, dialog_escape_rejects, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_esc_open(cx, c, up));
    settles(&mut s, "the dialog opens");
    expect2!(s.esc_up(), "it is up");
    s.key(Key_Escape, 0, "");
    settles(&mut s, "the key settles");
    expect2!(!s.esc_up(), "Escape closed it");
    expect_compare!(s.esc_closed(), 1);
    expect_compare!(s.esc_rejected(), 1);
});

// ComboBox: Space on a focused box opens the list.
rdil_test!(ControlsPass4, combo_space_opens, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_cb_focus(cx, c, up));
    settles(&mut s, "focus settles");
    s.key(Key_Space, 0, " ");
    settles(&mut s, "the key settles");
    expect2!(s.cb_up(), "Space opened the list");
});

// Right to left: a horizontal Slider runs from the right, and the TabBar's underline sits
// under the current tab wherever the mirrored row put it.
rdil_test!(ControlsPass4, rtl_slider_and_tab_underline, {
    let _l = Language::set("ar");
    let mut s = screen();
    let sl = s.rect("#sl");
    s.tap_at(sl.x + sl.w - 4.0, cy_(sl));
    settles(&mut s, "the tap settles");
    expect2!((s.sl_val() as f32) < 0.1, format!("a press at the right end of a mirrored slider is its start (got {})", s.sl_val()));
    let ta = s.rect("#tA");
    let bar = s.find("#bar").item();
    let cx = s.cx();
    let mut under = Rect::default();
    if let Some(bar) = bar {
        for k in (0..).map_while(|i| cx.tree.child_at(bar, i)) {
            let f = cx.tree.frame(k);
            if f.h > 0.0 && f.h <= 4.0 && f.w > 0.0 {
                under = f;
            }
        }
    }
    expect2!(under.w > 0.0, "the underline was found");
    expect2!((cx_(under) - cx_(ta)).abs() < 2.0, format!("the underline is under the first tab (tab centre {}, underline centre {})", cx_(ta), cx_(under)));
});

// The revealed side's empty part is still the row's: a tap there closes it.
rdil_test!(ControlsPass4, swipe_side_padding_tap_closes, {
    let mut s = screen();
    let r = s.rect("#sd");
    s.swipe_at(cx_(r), cy_(r), -200.0, 0.0, 250);
    settles(&mut s, "the swipe settles");
    s.tap_at(r.x + 30.0, cy_(r));
    settles(&mut s, "the tap settles");
    expect2!((s.row_pos() as f32).abs() < 0.01, "the row closed");
    expect_compare!(s.del_hits(), 0);
});

// DelayButton: activated at a full hold, checked by that release, unchecked by the
// next click.
rdil_test!(ControlsPass4, delay_button_checks_on_release_and_unchecks, {
    let mut s = screen();
    let r = s.rect("#db");
    s.press(1, cx_(r), cy_(r));
    s.frames(30);
    expect_compare!(s.db_activated(), 1);
    s.release(1, cx_(r), cy_(r));
    settles(&mut s, "the release settles");
    expect2!(s.db_checked(), "the release checked it");
    s.tap_at(cx_(r), cy_(r));
    settles(&mut s, "the click settles");
    expect2!(!s.db_checked(), "the next click unchecked it");
    expect2!((s.db_progress() as f32) < 0.01, "and the progress went back");
});

// the Tumbler wraps when it has at least visibleItemCount values; Up from the first is
// the last.
rdil_test!(ControlsPass4, tumbler_wraps_and_takes_keys, {
    let mut s = screen();
    expect2!(s.tum_wrap(), "five values over three rows wrap");
    call(&mut s, |k, cx, c, up| k.fn_tum_focus(cx, c, up));
    s.key(Key_Up, 0, "");
    settles(&mut s, "the key settles");
    expect_compare!(s.tum_index(), 4);
    s.key(Key_Down, 0, "");
    settles(&mut s, "the key settles");
    expect_compare!(s.tum_index(), 0);
});

// the interactive PageIndicator moves its own currentIndex.
rdil_test!(ControlsPass4, page_indicator_moves_current, {
    let mut s = screen();
    let r = s.rect("#pind");
    s.tap_at(r.x + r.w * (2.5 / 4.0), cy_(r));
    settles(&mut s, "the tap settles");
    expect_compare!(s.pind_index(), 2);
});

// the Slider: a tenth of the range (0 to 10 here) a key with no stepSize, and a horizontal
// one leaves Up and Down alone.
rdil_test!(ControlsPass4, slider_keys, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_ks_focus(cx, c, up));
    s.key(Key_Right, 0, "");
    settles(&mut s, "the key settles");
    expect2!((s.ks_val() as f32 - 6.0).abs() < 0.001, format!("Right stepped a tenth of the range (got {})", s.ks_val()));
    s.key(Key_Up, 0, "");
    settles(&mut s, "the key settles");
    expect2!((s.ks_val() as f32 - 6.0).abs() < 0.001, "Up did nothing on a horizontal slider");
});

rdil_test!(ControlsPass4, range_slider_and_spin_box_keys, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_rs_focus(cx, c, up));
    s.key(Key_Right, 0, "");
    settles(&mut s, "the key settles");
    expect2!((s.rs_first() as f32 - 0.3).abs() < 0.001, "Right moved the first handle");
    call(&mut s, |k, cx, c, up| k.fn_spin_focus(cx, c, up));
    s.key(Key_Up, 0, "");
    settles(&mut s, "the key settles");
    expect_compare!(s.spin_val(), 4);
});

// AbstractButton: a long press is still a click when nobody listens for pressAndHold;
// with a handler it says pressAndHold and not clicked.
rdil_test!(ControlsPass4, long_press_clicks_unless_heard, {
    let mut s: S = Screen::with(opts(960.0));
    settles(&mut s, "the screen settles");
    s.long_press("#lpPlain", 900);
    settles(&mut s, "the hold settles");
    expect_compare!(s.lp_plain_clicks(), 1);
    s.long_press("#lpHeard", 900);
    settles(&mut s, "the hold settles");
    expect_compare!(s.lp_holds(), 1);
    expect_compare!(s.lp_heard_clicks(), 0);
});

// Right to left: a SwipeView still opens on its currentIndex page (0), inside the view.
rdil_test!(ControlsPass4, rtl_swipe_view_shows_current_page, {
    let _l = Language::set("ar");
    let mut s = screen();
    expect_compare!(s.sv_index(), 0);
    let (bx, p0) = (s.rect("#svBox"), s.rect("#pg0"));
    expect2!((p0.x - bx.x).abs() < 1.0, format!("page 0 is the one in the view (page x {}, view x {})", p0.x, bx.x));
    // The next page is to the left: a swipe to the right reaches it.
    s.swipe_at(bx.x + 60.0, cy_(bx), 200.0, 0.0, 250);
    settles(&mut s, "the swipe settles");
    expect_compare!(s.sv_index(), 1);
    let p1 = s.rect("#pg1");
    expect2!((p1.x - bx.x).abs() < 1.0, format!("page 1 is in the view (x {})", p1.x));
    // A push slides in from the left.
    call(&mut s, |k, cx, c, up| k.fn_st_push(cx, c, up));
    s.frames(3);
    let (sb, inn) = (s.rect("#stBox"), s.rect("#sp1"));
    expect2!(inn.x < sb.x - 1.0, format!("the pushed page comes in from the left (x {})", inn.x));
    settles(&mut s, "the push settles");
});

// rtl_look_dtest.cpp: the pictures, both ways round (no goldens: both grab).
#[cfg(feature = "grab")]
rdil_test!(RtlLook, pictures, {
    use rdil_test_controls::style::rtl_look::RtlLook;
    for lang in ["en", "ar"] {
        let _l = Language::set(lang);
        let mut s: Screen<RtlLook> = Screen::with(ScreenOptions { width: 400.0, height: 560.0, scale: 2.0, ..Default::default() });
        expect2!(s.settle(2000), "the screen settles");
        expect2!(s.grab().ok(), "the frame was grabbed");
    }
});

rdil_test_main!();
