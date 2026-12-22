//! TextArea opens at its top (2026-10-09): DIL's
//! tests/regress/textarea-top-1009/textarea_top_1009_dtest.cpp against
//! screens/textarea-top-1009.dil. TextEdit puts the cursor at 0 on a text write; its
//! TextInput keeps it at the end.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::textarea_top_1009::TextAreaTop1009;
use rdil_ui::generated::NoUp;
use rdil_ui::{Ctx, Cx};

type P = TextAreaTop1009;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 420.0, height: 900.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

// Written, then focused, as an app's editor is opened.
rdil_test!(TextAreaTop, written_then_focused_opens_at_top, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open(cx, c, up));
    s.settle(2000);
    call(&mut s, |k, cx, c, up| k.fn_focus_it(cx, c, up));
    s.frames(10);
    expect2!(s.ta_h() > 300.0, format!("the text overflows the 200 dp view ({})", s.ta_h()));
    expect2!(s.ta_cursor() == 0, format!("the area's caret is at the start ({})", s.ta_cursor()));
    expect2!(s.sv_offset() < 0.5, format!("the view is at its top (offset {})", s.sv_offset()));
});

// The editor is reused: scrolled down from last time, then written again.
rdil_test!(TextAreaTop, rewritten_after_a_scroll_opens_at_top, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open(cx, c, up));
    s.settle(2000);
    call(&mut s, |k, cx, c, up| k.fn_scroll_down(cx, c, up));
    s.frames(5);
    expect2!(s.sv_offset() > 50.0, format!("scrolled down first ({})", s.sv_offset()));
    call(&mut s, |k, cx, c, up| k.fn_open(cx, c, up));
    call(&mut s, |k, cx, c, up| k.fn_focus_it(cx, c, up));
    s.frames(10);
    expect2!(s.ta_cursor() == 0, format!("the area's caret is at the start ({})", s.ta_cursor()));
    expect2!(s.sv_offset() < 0.5, format!("the view went back to its top (offset {})", s.sv_offset()));
});

// TextInput keeps the caret at the end of written text.
rdil_test!(TextAreaTop, text_field_caret_stays_at_end, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_open(cx, c, up));
    s.settle(2000);
    expect2!(s.tf_cursor() == s.tf_length(), format!("the field's caret is at the end ({} of {})", s.tf_cursor(), s.tf_length()));
});

rdil_test_main!();
