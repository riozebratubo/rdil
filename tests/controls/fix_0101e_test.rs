//! The controls audit of 2027-01-01 (the eighth), carried from DIL, against
//! screens/fix-0101e-probe.dil: a BottomSheet's first opening slides; CheckBox, RadioButton
//! and ToolButton are a whole number of dp high; a control that moves by itself stops where
//! it cannot be seen and starts again in sight; a focused read-only field asks for no
//! frames; a tint and an outline written alone are used; a finger going up from a Dial's
//! middle scrolls the page around it.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect, expect2, expect_compare, rdil_test, rdil_test_main};
use rdil_test_controls::style::fix_0101e_probe::Fix0101eProbe;
use rdil_ui::generated::NoUp;

type S = Screen<Fix0101eProbe>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 900.0, height: 900.0, scale: 1.0, ..Default::default() });
    s.set_size(900.0, 900.0);
    s.frames(3);
    s
}

/// Whether the screen comes to rest within two seconds of frames.
fn rests(s: &mut S) -> bool {
    s.frame();
    for _ in 0..120 {
        if s.at_rest() {
            return true;
        }
        s.frame();
    }
    false
}

fn whole(v: f64) -> bool {
    (v - v.round()).abs() < 0.01
}

rdil_test!(Fix0101e, a_sheets_first_opening_slides, {
    let mut s = screen();
    for round in 0..2 {
        // (call_with runs six frames: a third of the slide's way in)
        s.call_with(|k, cx, c| k.set_cmd(cx, c, 1));
        let part = s.sheet_h();
        s.frames(40);
        let full = s.sheet_h();
        expect!(full > 100.0);
        // A few frames in it is on its way, not there: the first opening used to be at
        // its whole height by the second frame.
        expect2!(part > 1.0 && part < full - 20.0, format!("opening {}: {part} of {full} after six frames", round + 1));
        s.call_with(|k, cx, c| k.set_cmd(cx, c, 2));
        s.frames(40);
        expect!(s.sheet_h() < 1.0);
    }
});

rdil_test!(Fix0101e, whole_heights_and_one_label_start, {
    let s = screen();
    expect!(whole(s.check_h()));
    expect!(whole(s.radio_h()));
    expect!(whole(s.tool_h()));
    expect_compare!(s.check_h(), s.radio_h());
    // The two labels start at the same place, whatever the ring's size.
    expect!((s.check_label() - s.radio_label()).abs() < 0.01);
});

rdil_test!(Fix0101e, out_of_sight_is_at_rest, {
    {
        let mut s = screen();
        s.call_with(|k, cx, c| {
            k.set_far_busy(cx, c, true);
            k.set_bar_busy(cx, c, true);
        });
        expect2!(rests(&mut s), "a BusyIndicator and a ProgressBar scrolled out of a list".to_string());
        s.call_with(|k, cx, c| k.fn_far_to(cx, c, &mut NoUp, 780.0));
        expect2!(!rests(&mut s), "scrolled into sight they move".to_string());
        s.call_with(|k, cx, c| k.fn_far_to(cx, c, &mut NoUp, 0.0));
        expect2!(rests(&mut s), "and out again they stop".to_string());
    }
    {
        let mut s = screen();
        s.call_with(|k, cx, c| k.set_page_busy(cx, c, true));
        expect2!(rests(&mut s), "a BusyIndicator on a SwipeView's other page".to_string());
        s.call_with(|k, cx, c| k.fn_page_to(cx, c, &mut NoUp, 1));
        expect2!(!rests(&mut s), "its page turned to".to_string());
        s.call_with(|k, cx, c| k.fn_page_to(cx, c, &mut NoUp, 0));
        expect2!(rests(&mut s), "and away again".to_string());
    }
    {
        let mut s = screen();
        s.call_with(|k, cx, c| k.set_clear_busy(cx, c, true));
        expect2!(rests(&mut s), "a BusyIndicator in a box of opacity 0".to_string());
        s.call_with(|k, cx, c| k.fn_clear_to(cx, c, &mut NoUp, 0.5));
        expect2!(!rests(&mut s), "the box half shown".to_string());
        s.call_with(|k, cx, c| k.fn_clear_to(cx, c, &mut NoUp, 0.0));
        expect2!(rests(&mut s), "and clear again".to_string());
    }
});

rdil_test!(Fix0101e, a_read_only_field_with_the_focus_is_at_rest, {
    let mut s = screen();
    s.call_with(|k, cx, c| k.fn_focus_read_only(cx, c, &mut NoUp));
    expect!(rests(&mut s));
});

rdil_test!(Fix0101e, a_tint_and_an_outline_written_alone, {
    let s = screen();
    expect!(s.tinted());
    expect!(!s.plain_tinted());
    expect_compare!(s.rim_width(), 1.0);
    expect_compare!(s.plain_rim(), 0.0);
});

rdil_test!(Fix0101e, a_finger_up_from_a_dials_middle_scrolls_the_page, {
    // The dial's middle: the page at (20, 300), the dial at (50, 100) in it, 200 square.
    let (x, y) = (20.0 + 50.0 + 100.0, 300.0 + 100.0 + 100.0);
    let mut s = screen();
    s.press(1, x, y);
    for i in 1..=12 {
        s.idle(20);
        s.pointer_move(1, x, y - 10.0 * i as f32);
    }
    s.idle(200);
    s.release(1, x, y - 120.0);
    s.frames(30);
    expect!(s.page_y() > 60.0);
    expect_compare!(s.dial_value(), 50.0);

    // Sideways from the middle it is the dial's, and the page stays.
    let mut t = screen();
    t.press(1, x, y);
    for i in 1..=6 {
        t.idle(20);
        t.pointer_move(1, x + 10.0 * i as f32, y);
    }
    t.idle(200);
    t.release(1, x + 60.0, y);
    t.frames(30);
    expect_compare!(t.page_y(), 0.0);
    expect!(t.dial_value() != 50.0);
});

rdil_test_main!();
