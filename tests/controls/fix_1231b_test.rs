//! The second controls audit of 2026-12-31, carried from DIL, against
//! screens/fix-1231b-probe.dil: Return on a SwipeDelegate, + and - on a TimePicker's boxes,
//! steps taken from off the grid, the wheel on a wrapping Dial, a clicked SpinBox's ring, a
//! TextArea's padding and a ComboBox's floating label.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::fix_1231b_probe::Fix1231b;
use rdil_ui::generated::NoUp;
use rdil_ui::input::{InputKind, LEFT_BUTTON, PointerDevice};
use rdil_ui::keys::*;

type S = Screen<Fix1231b>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 900.0, height: 900.0, scale: 1.0, ..Default::default() });
    s.frames(3);
    s
}

fn click(s: &mut S, x: f32, y: f32) {
    s.hover(x, y);
    s.input(InputKind::Press, 1, x, y, PointerDevice::Mouse, LEFT_BUTTON);
    s.frame();
    s.input(InputKind::Release, 1, x, y, PointerDevice::Mouse, LEFT_BUTTON);
    s.frames(3);
}

rdil_test!(Fix1231b, return_on_a_row, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_focus_item(cx, c, &mut NoUp));
    s.key(Key_Return, 0, "");
    s.call_with(|k, cx, c| k.fn_focus_swipe(cx, c, &mut NoUp));
    s.key(Key_Return, 0, "");
    expect_compare!(s.item_clicks(), 1);
    expect_compare!(s.swipe_clicks(), 1);
    s.key(Key_Space, 0, " ");
    expect_compare!(s.swipe_clicks(), 2);
});

// Tab from the dial's hour box to the minute box, the dial still on the hours.
rdil_test!(Fix1231b, plus_on_the_minute_box, {
    let mut s = screen();
    let r = s.rect("#tp");
    click(&mut s, r.x + r.w * 0.5 - 60.0, r.y + 40.0);
    s.key(Key_Tab, 0, "");
    s.key(Key_Up, 0, "");
    expect_compare!(s.minute(), 21);
    s.key(Key_Plus, 0, "+");
    expect_compare!(s.hour(), 9);
    expect_compare!(s.minute(), 22);
});

rdil_test!(Fix1231b, steps_from_off_the_grid, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_focus_slider(cx, c, &mut NoUp));
    s.key(Key_Right, 0, "");
    s.call_with(|k, cx, c| k.fn_focus_range(cx, c, &mut NoUp));
    s.key(Key_Right, 0, "");
    s.call_with(|k, cx, c| k.fn_focus_page(cx, c, &mut NoUp));
    s.key(Key_PageUp, 0, "");
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    expect2!(near(s.slider_value(), 0.3), format!("{}", s.slider_value()));
    expect2!(near(s.range_first(), 0.3) && near(s.range_second(), 0.75), format!("{}..{}", s.range_first(), s.range_second()));
    // On a step: a page from 0.25 is not 0.45.
    let tenths = s.page_value() * 10.0;
    expect2!(near(tenths, tenths.round()), format!("{}", s.page_value()));
});

rdil_test!(Fix1231b, a_wrapping_dial, {
    let mut s = screen();
    let r = s.rect("#dl");
    s.hover(r.x + r.w * 0.5, r.y + r.h * 0.5);
    s.wheel(r.x + r.w * 0.5, r.y + r.h * 0.5, 0.0, 1.0);
    s.frames(3);
    expect_compare!(s.dial_value(), 0.0);
    s.call_with(|k, cx, c| k.fn_focus_dial(cx, c, &mut NoUp));
    s.key(Key_Up, 0, "");
    expect_compare!(s.dial_value(), 1.0);
});

rdil_test!(Fix1231b, a_mouse_on_a_spin_boxs_number, {
    let mut s = screen();
    let r = s.rect("#plainSpin");
    click(&mut s, r.x + r.w * 0.5, r.y + r.h * 0.5);
    expect!(!s.plain_ring());
    expect!(s.plain_focus());
    let r = s.rect("#editSpin");
    click(&mut s, r.x + r.w * 0.5, r.y + r.h * 0.5);
    expect!(s.edit_ring());
});

// A TextArea as far from its foot as from its top; a label up over a pick, down with none.
rdil_test!(Fix1231b, sizes_and_labels, {
    let s = screen();
    expect_compare!(s.area_top(), s.area_bottom());
    expect!(s.picked_floats());
    expect!(!s.unpicked_floats());
});

rdil_test_main!();
