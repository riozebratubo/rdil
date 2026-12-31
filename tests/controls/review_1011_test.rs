//! Controls review PASS 17 (2026-10-11), orthogonality of sizes, edges and UX: DIL's
//! tests/regress/controls-1011/controls_1011_dtest.cpp against screens/controls-1011-probe.dil.
//! Some checks are gated on a style's metrics, as DIL's; the fluent row case needs
//! `--features grab`.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1011_probe::ControlsProbe1011;
use rdil_test_controls::style::theme::Theme as T;
use rdil_ui::generated::NoUp;

type S = Screen<ControlsProbe1011>;

/// With DIL's test timing (D85): the Theme is made before the face is installed, as DIL's
/// globals are at static initialization, so its `textSize(16sp)` is the em (16) here as in
/// DIL's dtest; an app's Theme sees the face in both.
fn screen() -> S {
    use rdil_render::font;
    // the face goes for the screen's first frame, which makes the Theme (the face is the
    // thread's: an earlier case of this program installed it), and comes back after
    rdil_test::screen::install_default_font(1.0);
    let (face, family) = (font::default_face(), font::default_family());
    rdil_test::screen::use_default_font(false);
    font::set_default_family("");
    font::set_default(font::FaceId::NONE, 16.0);
    let mut s: S = Screen::with(ScreenOptions { width: 420.0, height: 1000.0, scale: 1.0, ..Default::default() });
    font::set_default_family(&family);
    font::set_default(face, 16.0);
    rdil_test::screen::use_default_font(true);
    expect2!(s.settle(2000), "the screen settles");
    s
}

// The row-look SpinBox centres its - and + on the number.
rdil_test!(ControlsPass17, spin_box_row_look_centres_its_buttons_on_the_number, {
    let mut s = screen();
    if T::spin_box_outlined(s.cx()) {
        return; // the outlined look: skipped
    }
    // (the button: its sign is drawn, not a text, since 2026-12-31)
    let (sp, mi) = (s.rect("#spn"), s.rect("#spn Button:nth(0)"));
    let (want, got) = (sp.y + sp.h * 0.5, mi.y + mi.h * 0.5);
    expect2!((got - want).abs() <= 1.0, format!("the - of a SpinBox is centred at y {got}; the control's middle is {want} (SpinBox {sp:?}, '-' {mi:?})"));
});

// A CheckBox, a RadioButton and a Switch with the same label stand the same height.
rdil_test!(ControlsPass17, check_box_radio_button_and_switch_share_a_height, {
    let mut s = screen();
    let (cb, rb, sw) = (s.rect("#cbx"), s.rect("#rbx"), s.rect("#swx"));
    expect2!((cb.h - rb.h).abs() <= 0.5, format!("a CheckBox is {} tall beside a RadioButton of {} with the same label", cb.h, rb.h));
    if T::switch_min_height(s.cx()) as f32 >= T::touch_target(s.cx()) as f32 - 0.01 {
        expect2!((cb.h - sw.h).abs() <= 0.5, format!("a CheckBox is {} tall beside a Switch of {} (Switch {sw:?})", cb.h, sw.h));
    }
});

// A bare CheckBox or RadioButton centres its box in its own width.
rdil_test!(ControlsPass17, bare_check_box_and_radio_button_centre_their_box, {
    let mut s = screen();
    let (cb, rb) = (s.rect("#cbb"), s.rect("#rbb"));
    let cb_mid = s.cbb_ind_x() as f32 + s.cbb_ind_w() as f32 * 0.5;
    let rb_mid = s.rbb_ind_x() as f32 + s.rbb_ind_w() as f32 * 0.5;
    expect2!((cb_mid - cb.w * 0.5).abs() <= 0.5, format!("a bare CheckBox's box is centred at x {cb_mid} in a control {} wide; it centres it", cb.w));
    expect2!((rb_mid - rb.w * 0.5).abs() <= 0.5, format!("a bare RadioButton's ring is centred at x {rb_mid} in a control {} wide; it centres it", rb.w));
});

// A CheckDelegate, a SwipeDelegate and a MenuItem grow with their font like an ItemDelegate.
rdil_test!(ControlsPass17, check_swipe_and_menu_rows_grow_with_their_font_like_an_item_delegate, {
    let mut s = screen();
    let (id, cd, sd, inn) = (s.rect("#idb"), s.rect("#cdb"), s.rect("#sdb"), s.rect("#idn"));
    expect2!(id.h > inn.h + 0.5, format!("the control: an ItemDelegate with a 60 px face ({}) is taller than one with the default ({})", id.h, inn.h));
    expect2!((cd.h - id.h).abs() <= 0.5, format!("a CheckDelegate with a 60 px face is {} tall; an ItemDelegate with the same face is {}", cd.h, id.h));
    expect2!((sd.h - id.h).abs() <= 0.5, format!("a SwipeDelegate with a 60 px face is {} tall; an ItemDelegate with the same face is {}", sd.h, id.h));
    s.call_with(|k, cx, c| k.fn_open_menu(cx, c, &mut NoUp));
    expect2!(s.settle(2000), "the menu settles");
    expect2!(s.menu_opened(), "the menu is open");
    let (mb, mn) = (s.rect("#mib"), s.rect("#min"));
    expect2!(mb.h > mn.h + 0.5, format!("a MenuItem with a 60 px face is {} tall beside one with the default of {}", mb.h, mn.h));
});

// A TabButton outside a TabBar is tabHeight tall.
rdil_test!(ControlsPass17, tab_button_outside_a_bar_is_tab_height_tall, {
    let mut s = screen();
    let t = s.rect("#lone");
    let th = T::tab_height(s.cx()) as f32;
    expect2!((t.h - th).abs() <= 0.5, format!("a TabButton in a 150 dp box is {} tall; Theme.tabHeight is {th} ({t:?})", t.h));
});

// In a pill-button style, a DelayButton rounds like a Button of the same height.
rdil_test!(ControlsPass17, delay_button_rounds_like_a_button_of_the_same_height, {
    let mut s = screen();
    if !T::button_full_round(s.cx()) || T::delay_bar_height(s.cx()) as f32 > 0.0 {
        return;
    }
    let (b, d) = (s.rect("#bt64"), s.rect("#db64"));
    expect2!((b.h - d.h).abs() <= 0.5, format!("both stand 64 tall ({b:?}, {d:?})"));
    expect2!((s.bt64_radius() as f32 - s.db64_radius() as f32).abs() <= 0.5, format!("a 64 dp Button rounds by {}; a 64 dp DelayButton by {}", s.bt64_radius(), s.db64_radius()));
});

// A disabled checked ToolButton still differs from a disabled unchecked one.
rdil_test!(ControlsPass17, disabled_checked_tool_button_still_differs_from_an_unchecked_one, {
    let mut s = screen();
    if (T::flat_checked_button_color(s.cx()).v >> 24) == 0 {
        return; // this style gives a checked toggle no fill (material2): skipped
    }
    let (on_fill, off_fill, on_ink, off_ink) = (s.tb_on_fill().v, s.tb_off_fill().v, s.tb_on_ink().v, s.tb_off_ink().v);
    expect2!(on_fill != off_fill || on_ink != off_ink, format!("a disabled checked ToolButton draws fill {on_fill:08x} ink {on_ink:08x}; a disabled unchecked one fill {off_fill:08x} ink {off_ink:08x} -- the same"));
});

// A checked ItemDelegate takes the highlight ink with the highlight fill.
rdil_test!(ControlsPass17, checked_item_delegate_takes_the_highlight_ink_with_the_highlight_fill, {
    let s = screen();
    let (c_fill, h_fill, c_ink, h_ink) = (s.idc_fill().v, s.idh_fill().v, s.idc_ink().v, s.idh_ink().v);
    expect2!(c_fill == h_fill, format!("the control: a checked row's fill {c_fill:08x} is the highlighted row's {h_fill:08x}"));
    expect2!(c_ink == h_ink, format!("a checked row's ink is {c_ink:08x}; a highlighted row's is {h_ink:08x} (both sit on the highlight fill)"));
});

// (fluent) A checked row draws the highlight patch like a highlighted row.
#[cfg(feature = "grab")]
rdil_test!(ControlsPass17, fluent_checked_row_draws_the_highlight_patch_like_a_highlighted_row, {
    let mut s = screen();
    if (T::switch_width(s.cx()) as f32 - 40.0).abs() > 0.01 {
        return; // not the fluent style: skipped
    }
    let (c, h) = (s.grab_of("#pdc"), s.grab_of("#pdh"));
    expect2!(c.ok() && h.ok(), "both rows grab");
    let (mut diff, mut worst) = (0, 0);
    let y = c.h / 2;
    for x in 0..3.min(c.w).min(h.w) {
        let (i, j) = (((y * c.w + x) * 4) as usize, ((y * h.w + x) * 4) as usize);
        for k in 0..3 {
            worst = worst.max((i32::from(c.rgba[i + k]) - i32::from(h.rgba[j + k])).abs());
        }
        if worst >= 6 {
            diff += 1;
        }
    }
    expect2!(diff == 0, format!("at the row's left edge (inside WinUI's 4 dp inset) a checked row and a highlighted row differ by up to {worst}"));
});

rdil_test_main!();
