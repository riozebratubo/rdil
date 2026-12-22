//! Controls review 31 (2026-11-22) fixes: DIL's
//! tests/regress/controls-1122e/controls_1122e_dtest.cpp against
//! screens/controls-1122e-probe.dil. The seam check of the loading morphs (#6's last case)
//! is rdil-ui expressive's unit test `a_morph_ends_where_the_next_begins`.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{compare, compare_near, rdil_test, rdil_test_main, verify};
use rdil_test_controls::style::controls_1122e_probe::Controls1122eProbe;
use rdil_test_controls::style::theme::Theme as T;
use rdil_ui::generated::NoUp;
use rdil_ui::item::Kind;
use rdil_ui::keys::*;
use rdil_ui::{menubar, Args, Color, Cx};

type P = Controls1122eProbe;
type S = Screen<P>;

fn screen() -> S {
    Screen::with(ScreenOptions { width: 1200.0, height: 900.0, scale: 1.0, ..Default::default() })
}

fn handle_w(s: &mut S) -> f64 {
    T::split_handle_width(s.cx())
}

// ---- 1. ToolBar: its padding counts in its height ----------------------------
rdil_test!(R31ToolBar, padding_counts_in_the_height, {
    let mut s = screen();
    s.frames(4);
    println!("  bar {:.1}, button y {:.1} h {:.1}", s.tb_h(), s.tb_btn_y(), s.tb_btn_h());
    verify!(s.tb_btn_h() > 0.0);
    // 12 above and 12 below the button, and the button not squashed.
    compare_near!(s.tb_h(), s.tb_btn_h() + 24.0, 1.0);
});

// ---- 2. SplitView: the last pane fills; limits hold ---------------------------
rdil_test!(R31Split, with_no_fill_pane_the_last_takes_the_resize, {
    let mut s = screen();
    s.frames(6);
    let h = handle_w(&mut s);
    compare_near!(s.pa_w(), 200.0, 1.0);
    compare_near!(s.pb_w(), 500.0 - 200.0 - h, 1.0);
    s.call_with(|k, cx, c| k.fn_dil_p_set_sv_w(cx, c, &mut NoUp, 1000.0));
    s.frames(6);
    println!("  at 1000: a {:.1} b {:.1}", s.pa_w(), s.pb_w());
    compare_near!(s.pa_w(), 200.0, 1.0);
    compare_near!(s.pb_w(), 1000.0 - 200.0 - h, 1.0);
    s.call_with(|k, cx, c| k.fn_dil_p_set_sv_w(cx, c, &mut NoUp, 400.0));
    s.frames(6);
    compare_near!(s.pa_w(), 200.0, 1.0);
    compare_near!(s.pb_w(), 400.0 - 200.0 - h, 1.0);
});

rdil_test!(R31Split, a_fill_pane_at_its_maximum_leaves_the_rest_inside_their_limits, {
    let mut s = screen();
    s.frames(6);
    let h = handle_w(&mut s);
    s.call_with(|k, cx, c| k.fn_dil_p_set_sv2_w(cx, c, &mut NoUp, 1400.0));
    s.frames(6);
    println!("  at 1400: a {:.1} b {:.1} c {:.1}", s.qa_w(), s.qb_w(), s.qc_w());
    verify!(s.qb_w() <= 400.5);
    verify!(s.qa_w() <= 300.5);
    compare_near!(s.qb_w(), 400.0, 1.0);
    compare_near!(s.qa_w() + s.qb_w() + s.qc_w(), 1400.0 - 2.0 * h, 1.5);
    compare_near!(s.qa_w(), 300.0, 1.0);
});

// ---- 3. Alt: only a bar of the window the key came to -------------------------
rdil_test!(R31MenuBar, alt_focuses_this_windows_bar_and_not_another, {
    let mut s = screen();
    s.frames(4);
    verify!(!s.file_focus());
    // From a tree that is not this screen's (another window's frame): no bar.
    s.call_with(|k, cx, c| {
        let other = cx.tree.create(Kind::Rectangle(Default::default()));
        let mut d = |cx: &mut Cx, f, a: &mut Args| k.dil_fire_out(cx, c, f, a, &mut NoUp);
        menubar::toggle_keys(cx, &mut d, other);
        cx.tree.destroy(other);
    });
    s.frames(2);
    verify!(!s.file_focus());
    verify!(!menubar::keys_on(s.cx()));
    // The Alt tap delivered to this screen: its bar.
    s.key(Key_Alt, 0, "");
    s.frames(2);
    verify!(s.file_focus());
    verify!(menubar::keys_on(s.cx()));
    s.key(Key_Alt, 0, "");
    s.frames(2);
    verify!(!menubar::keys_on(s.cx()));
});

// ---- 5. Swatches: the alpha first ---------------------------------------------
rdil_test!(R31Swatches, hex_puts_the_alpha_first, {
    let mut s = screen();
    s.frames(2);
    let (mut got, mut solid) = (String::new(), String::new());
    s.call_with(|k, cx, c| {
        got = k.fn_sw_hex(cx, c, &mut NoUp, Color::rgba(255, 0, 0, 128));
        solid = k.fn_sw_hex(cx, c, &mut NoUp, Color::rgba(0, 255, 0, 255));
    });
    compare!(got, "#80FF0000");
    compare!(solid, "#00FF00");
});

// ---- 6. LoadingIndicator: shapes in turn, seamless ends ------------------------
rdil_test!(R31Loading, the_outline_holds_between_morphs_and_steps_round, {
    let mut s = screen();
    s.frames(2);
    s.advance(500);
    // 390 ms of morph, then the hold.
    compare_near!(s.li_morph(), 1.0, 1e-6);
    let first = s.li_shape();
    s.advance(300);
    compare!(s.li_shape(), (first + 1) % 7);
    verify!(s.li_morph() < 1.0);
});

// The 260 ms each shape holds turn in fast frames.
rdil_test!(R31Loading, a_held_shape_turns_in_fast_frames, {
    let mut s = screen();
    s.frames(4);
    let (fast, full) = s.host_for(650 * 4);
    println!("  {fast} fast, {full} full frames in 2.6 s");
    verify!(fast > (fast + full) / 4);
});

rdil_test_main!();
