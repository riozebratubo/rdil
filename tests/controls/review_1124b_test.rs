//! Controls review 2026-11-24b, pass 40 (DIL's tests/controls-core/review_1124b_probe_dtest.cpp),
//! against screens/review-1124b-probe.dil, with a real face so text draws and snaps:
//! a SwipeDelegate swiped open and closed draws its label where an untouched one does; a
//! checked DelayButton at full progress shows no sweep; the colour pairs the review
//! measured, light and dark, read from the Theme alone. The picture half of the first case
//! needs `--features grab` (a frame drawn through OpenGL).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect_compare, expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::review_1124b_probe::Review1124b;
use rdil_test_controls::style::theme::Theme as T;
use rdil_ui::generated::NoUp;
use rdil_ui::{Color, Cx};

type S = Screen<Review1124b>;

fn screen(dark: bool) -> S {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../from-dil");   // DIL's fonts, copied
    let face = rdil_render::font::load_file(&format!("{root}/dil/fonts/roboto-flex/RobotoFlex-Regular.ttf"));
    if face.is_some() {
        rdil_render::font::set_default(face, 16.0);
    }
    Screen::with_setup(ScreenOptions { width: 600.0, height: 400.0, scale: 1.0, ..Default::default() }, |cx| T::set_dark(cx, dark))
}

// ---- WCAG 2 contrast ----

#[derive(Clone, Copy)]
struct Rgb {
    r: f64,
    g: f64,
    b: f64,
    a: f64,
}

fn rgb(c: Color) -> Rgb {
    let v = c.v;
    Rgb { r: f64::from(v & 0xff) / 255.0, g: f64::from((v >> 8) & 0xff) / 255.0, b: f64::from((v >> 16) & 0xff) / 255.0, a: f64::from((v >> 24) & 0xff) / 255.0 }
}

/// `top` over `under` (which is taken as opaque).
fn over(top: Rgb, under: Rgb) -> Rgb {
    Rgb { r: top.r * top.a + under.r * (1.0 - top.a), g: top.g * top.a + under.g * (1.0 - top.a), b: top.b * top.a + under.b * (1.0 - top.a), a: 1.0 }
}

fn lum(c: Rgb) -> f64 {
    let lin = |v: f64| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

fn ratio(ink: Rgb, bg: Rgb) -> f64 {
    let (a, b) = (lum(over(ink, bg)), lum(bg));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn at_least(got: f64, want: f64, what: &str, dark: bool) -> (bool, String) {
    (got >= want, format!("{what} ({}): {got:.2}:1, want {want:.1}:1", if dark { "dark" } else { "light" }))
}

rdil_test!(Ctl1124bSwipe, open_close_round_trip_lands_where_it_began, {
    let mut s = screen(false);
    s.settle(2000);
    let before = s.rect("#sd text:'Swipe me'").x;
    let rest = s.rect("#sdRest text:'Swipe me'").x;
    expect_compare!(before, rest);
    s.call_with(|k, cx, c| k.fn_open_swipe(cx, c, &mut NoUp));
    s.advance(1000);
    s.settle(2000);
    s.call_with(|k, cx, c| k.fn_close_swipe(cx, c, &mut NoUp));
    s.advance(1000);
    s.settle(2000);
    let after = s.rect("#sd text:'Swipe me'").x;
    expect2!(after == before, format!("label x {after:.9} after the round trip, {before:.9} before"));
    // And it draws as the untouched row below it does.
    #[cfg(feature = "grab")]
    {
        let all = s.grab();
        let (a, b) = (s.rect("#sd"), s.rect("#sdRest"));
        let (ca, cb) = (all.crop(a.x, a.y, a.w, a.h), all.crop(b.x, b.y, b.w, b.h));
        expect!(ca.ok() && cb.ok() && ca.w == cb.w && ca.h == cb.h && ca.rgba == cb.rgba);
    }
});

rdil_test!(Ctl1124bDelay, checked_full_shows_no_sweep, {
    let mut s = screen(false);
    s.settle(2000);
    expect_compare!(s.prop("#dbFull", "checked"), "true");
    expect_compare!(s.prop("#dbFull", "progress"), "1");
    // material2's foot track stays (coloured for checked, off the label).
    let want = if T::delay_bar_height(s.cx()) > 0.0 { "1" } else { "0" };
    expect_compare!(s.prop("#dbFull", "dil_shownProgress"), want);
    // Unchecked again, the sweep is drawn as it drains.
    s.call_with(|k, cx, c| k.fn_uncheck_delay(cx, c, &mut NoUp));
    expect!(s.prop("#dbFull", "dil_shownProgress") != "0");
});

rdil_test!(Ctl1124bColours, measured_pairs_read, {
    for dark in [false, true] {
        let mut s = screen(dark); // the theme's bindings settled for this mode
        s.settle(2000);
        let cx: &Cx = s.cx();
        // SpinBox: its number on its box, where the box is the fill (not an outlined field).
        if !T::spin_box_outlined(cx) {
            let bx = over(rgb(T::spin_box_color(cx)), rgb(T::window(cx)));
            let (ok, m) = at_least(ratio(rgb(T::label_color(cx)), bx), 4.5, "SpinBox number on its box", dark);
            expect2!(ok, m);
            let (ok, m) = at_least(ratio(rgb(T::flat_button_text_color(cx)), bx), 3.0, "SpinBox -/+ on its box", dark);
            expect2!(ok, m);
        }
        // ComboBox list: the current row's text on its fill.
        if T::combo_current_fill(cx) && !T::combo_rows_accent(cx) {
            let card = over(rgb(T::combo_popup_color(cx)), rgb(T::window(cx)));
            let row = over(rgb(T::combo_row_highlight(cx)), card);
            let (ok, m) = at_least(ratio(rgb(T::combo_row_highlight_text(cx)), row), 4.5, "ComboBox current row", dark);
            expect2!(ok, m);
        }
        // A style copying a platform's look keeps the platform's numbers.
        let platform_look = T::combo_rows_accent(cx) || T::combo_current_check(cx);
        if !platform_look {
            let fill = over(rgb(T::highlighted_button_color(cx)), rgb(T::window(cx)));
            let (ok, m) = at_least(ratio(rgb(T::highlighted_button_text_color(cx)), fill), 4.5, "highlighted Button", dark);
            expect2!(ok, m);
            let (ok, m) = at_least(ratio(rgb(T::flat_highlighted_button_text_color(cx)), rgb(T::window(cx))), 4.5, "accent text on the page", dark);
            expect2!(ok, m);
            let (ok, m) = at_least(ratio(rgb(T::placeholder_text(cx)), rgb(T::window(cx))), 4.5, "placeholder", dark);
            expect2!(ok, m);
        }
        // material2's default accent at its theme shade: Pink 500 light, Pink 200 dark.
        if T::combo_rows_accent(cx) && !T::custom_accent(cx) {
            let want: u32 = if dark { 0xffb1_8ff4 } else { 0xff63_1ee9 }; // ABGR of #f48fb1 / #e91e63
            expect_compare!(T::accent(cx).v, want);
        }
    }
});

rdil_test_main!();
