//! The display's scale (or an app's zoom) changed while a view is hidden, against
//! screens/scale-hidden-probe.dil: what is written to contentX meanwhile is in the new
//! scale's pixels, and is not brought along again when the view is shown (2026-12-29).
//! DIL's tests/runtime-layout/scale_change_probe_dtest.cpp.

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::scale_hidden_probe::{ScaleCovered, ScaleHidden};
use rdil_ui::generated::NoUp;

fn options() -> ScreenOptions {
    rdil_test_controls::install_font();
    ScreenOptions { width: 400.0, height: 300.0, scale: 1.0, ..Default::default() }
}

fn show(s: &mut Screen<ScaleHidden>, on: bool) {
    s.call_with(|k, cx, c| k.fn_show(cx, c, &mut NoUp, on));
    s.frames(3);
}

rdil_test!(ScaleHidden, a_pager_covered_meanwhile_is_on_its_page, {
    for zoom in [1.25f32, 0.8] {
        let mut s = Screen::<ScaleCovered>::with(options());
        s.frames(80);
        let x = s.rect("#p1").x;
        expect2!(x.abs() < 0.6, format!("on its page at first: {x}"));
        s.call_with(|k, cx, c| k.fn_cover(cx, c, &mut NoUp));
        s.frames(80);
        s.set_size(400.0 / zoom, 300.0 / zoom); // the same pixels, in the same frame
        s.set_scale(zoom);
        s.frames(6);
        s.call_with(|k, cx, c| k.fn_uncover(cx, c, &mut NoUp));
        s.frames(80);
        let r = s.rect("#p1");
        expect2!(r.x.abs() < 0.6, format!("on its page at {zoom}: {}", r.x));
        expect2!((r.w - 400.0).abs() < 0.6, format!("as wide as the window at {zoom}: {}", r.w));
    }
});

rdil_test!(ScaleHidden, a_position_written_while_hidden_is_the_new_scales, {
    let mut s = Screen::<ScaleHidden>::with(options());
    s.frames(3);
    s.call_with(|k, cx, c| k.fn_write(cx, c, &mut NoUp, 100.0));
    s.frames(3);
    show(&mut s, false);
    s.set_scale(2.0);
    s.frames(6);
    s.call_with(|k, cx, c| k.fn_write(cx, c, &mut NoUp, 250.0));
    s.frames(3);
    show(&mut s, true);
    s.frames(10);
    let x = s.rect("#mark").x;
    expect2!((x - 100.0).abs() < 0.6, format!("(300 - 250) dp: {x}"));
});

rdil_test_main!();
