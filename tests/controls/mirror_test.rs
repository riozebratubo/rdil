//! Controls under LayoutMirroring and in a right-to-left language (DIL's
//! tests/controls-core/mirror_1112_probe_dtest.cpp), against screens/mirror-1112-probe.dil.
//! The numbers are those recorded in the review of
//! 2026-11-12d; the comment beside a check is what DIL said before.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect_compare, expect_near, rdil_test, rdil_test_main};
use rdil_test_controls::style::mirror_1112_probe::{Mirror1112, Mirror1112Image, Mirror1112Language, Mirror1112Swipe};
use rdil_ui::generated::NoUp;
use rdil_ui::input::{InputKind, LEFT_BUTTON, PointerDevice};
use rdil_ui::Component;

fn screen<T: Component>() -> Screen<T> {
    rdil_test_controls::install_font();
    Screen::with(ScreenOptions { width: 400.0, height: 400.0, scale: 1.0, ..Default::default() })
}

fn key<T: Component>(s: &mut Screen<T>, k: i32) {
    s.cx().tree.key(true, k, 0, "", false);
    s.frames(2);
    s.cx().tree.key(false, k, 0, "", false);
    s.frames(2);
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

// expected: "slider true 0.70 pb true 0.70 sw true sb true"; Left then gives 0.40, and the Dial
// 0.60.
rdil_test!(Mirror1112, controls_follow_layout_mirroring, {
    let mut s = screen::<Mirror1112>();
    s.settle(2000);
    s.frames(3);
    expect!(s.slider_mirrored()); // false
    expect_near!(s.slider_at(), 0.7, 0.001); // 0.3
    expect!(s.bar_mirrored()); // false
    expect_near!(s.bar_at(), 0.7, 0.001); // 0.3
    expect!(s.switch_mirrored()); // false
    expect!(s.spin_mirrored()); // false
    // Left is towards the end of a mirrored slider. A dial's face is not turned over, so
    // its keys are not either: Left turns it down in every language (controls review
    // 2026-12-25d; it went up, the needle to the right).
    s.call_with(|k, cx, c| k.fn_to_slider(cx, c, &mut NoUp));
    s.frames(2);
    key(&mut s, rdil_ui::keys::Key_Left);
    expect_near!(s.slider_value(), 0.4, 0.001); // 0.2
    s.call_with(|k, cx, c| k.fn_to_dial(cx, c, &mut NoUp));
    s.frames(2);
    key(&mut s, rdil_ui::keys::Key_Left);
    expect_near!(s.dial_value(), 0.4, 0.001);
    // A press a quarter of the way along from the left is three quarters of the way up a
    // mirrored slider.
    let m = PointerDevice::Mouse;
    s.input(InputKind::Press, 0, 125.0, 34.0, m, LEFT_BUTTON);
    s.frames(2);
    s.input(InputKind::Move, 0, 127.0, 34.0, m, LEFT_BUTTON);
    s.frames(2);
    s.input(InputKind::Move, 0, 125.0, 34.0, m, LEFT_BUTTON);
    s.frames(2);
    s.input(InputKind::Release, 0, 125.0, 34.0, m, LEFT_BUTTON);
    s.frames(2);
    let v = s.slider_value();
    expect!(v > 0.65 && v < 0.85);
    // Turned back while it runs: expected "unflipped false 0.40 false".
    s.call_with(|k, cx, c| k.set_flipped(cx, c, false));
    s.settle(2000);
    s.frames(3);
    expect!(!s.slider_mirrored());
    expect_near!(s.slider_at(), v, 0.001);
    expect!(!s.spin_mirrored());
});

// Arabic, and nothing written: the screen is mirrored and its controls with it, the part
// that writes `LayoutMirroring.enabled: false` is not, and a popup is laid out right to
// left too.
rdil_test!(Mirror1112, the_language_decides_where_nothing_is_written, {
    let _ar = Language::set("ar");
    let mut s = screen::<Mirror1112Language>();
    s.settle(2000);
    s.frames(3);
    expect!(s.row_turned());
    expect!(s.follows_mirrored());
    expect!(!s.kept_mirrored()); // true
    expect_near!(s.kept_at(), 0.3, 0.001); // 0.7
    s.call_with(|k, cx, c| k.fn_show(cx, c, &mut NoUp));
    s.settle(2000);
    s.frames(3);
    expect!(s.pop_row_turned()); // false
    expect!(s.pop_mirrored());
});

// ...and in a left-to-right language none of it is.
rdil_test!(Mirror1112, nothing_is_mirrored_left_to_right, {
    let _en = Language::set("");
    let mut s = screen::<Mirror1112Language>();
    s.settle(2000);
    s.frames(3);
    expect!(!s.row_turned());
    expect!(!s.follows_mirrored());
    expect!(!s.kept_mirrored());
    s.call_with(|k, cx, c| k.fn_show(cx, c, &mut NoUp));
    s.settle(2000);
    s.frames(3);
    expect!(!s.pop_row_turned());
    expect!(!s.pop_mirrored());
});

// The pages of a mirrored SwipeView run from the right: a short drag leaves it on its first
// page, and the next page is brought in from the left.
rdil_test!(Mirror1112, a_mirrored_swipe_view_starts_on_its_first_page, {
    let mut s = screen::<Mirror1112Swipe>();
    s.settle(2000);
    s.frames(3);
    let t = PointerDevice::Touch;
    let drag = |s: &mut Screen<Mirror1112Swipe>, from: f32, to: f32| {
        s.input(InputKind::Press, 0, from, 40.0, t, LEFT_BUTTON);
        s.frames(2);
        for i in 1..=5 {
            s.input(InputKind::Move, 0, from + (to - from) * i as f32 / 5.0, 40.0, t, LEFT_BUTTON);
            s.frames(2);
        }
        s.input(InputKind::Release, 0, to, 40.0, t, LEFT_BUTTON);
        s.frames(2);
        s.idle(700);
        s.frames(3);
    };
    expect_compare!(s.page(), 0);
    drag(&mut s, 200.0, 184.0);
    expect_compare!(s.page(), 0); // 3
    drag(&mut s, 80.0, 330.0); // the page to the left comes in
    expect_compare!(s.page(), 1);
    drag(&mut s, 330.0, 80.0);
    expect_compare!(s.page(), 0);
});

// An Image is an Item: LayoutMirroring.enabled written on it mirrors its layout and leaves
// the picture as it is; `mirror` turns the picture and leaves the layout.
rdil_test!(Mirror1112, layout_mirroring_on_an_image_is_not_its_mirror, {
    let mut s = screen::<Mirror1112Image>();
    s.settle(2000);
    s.frames(3);
    expect!(!s.picture_turned()); // true
    expect!(s.layout_turned()); // false
    expect!(s.row_turned()); // false
    expect!(s.other_turned());
    expect!(!s.other_layout());
});

rdil_test_main!();
