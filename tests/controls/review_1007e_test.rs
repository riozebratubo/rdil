//! Controls review PASS 10 (2026-10-07): DIL's tests/regress/controls-1007e/controls_1007e_dtest.cpp
//! against screens/controls-1007e-probe.dil. The ripple case looks at pictures (`--features
//! grab`) and shows only in a style whose buttons keep insets (material2).

use rdil_test::screen::{Screen, ScreenOptions};
use rdil_test::{expect2, rdil_test, rdil_test_main};
use rdil_test_controls::style::controls_1007e_probe::ControlsProbe1007e;
use rdil_ui::generated::NoUp;
use rdil_ui::{Ctx, Cx};

type P = ControlsProbe1007e;
type S = Screen<P>;

fn screen() -> S {
    let mut s: S = Screen::with(ScreenOptions { width: 420.0, height: 900.0, scale: 1.0, ..Default::default() });
    expect2!(s.settle(2000), "the screen settles");
    s
}

fn call(s: &mut S, f: fn(&mut P, &mut Cx, &Ctx, &mut NoUp)) {
    s.call_with(|k, cx, c| f(k, cx, c, &mut NoUp));
}

// each handle's value is clamped against the OTHER handle as it is written.
rdil_test!(ControlsPass10, range_slider_write_clamps_the_written_handle, {
    let mut s = screen();
    expect2!((s.rsb_first() - 20.0).abs() < 0.001 && (s.rsb_second() - 80.0).abs() < 0.001, format!("the pair starts at 20/80: {}/{}", s.rsb_first(), s.rsb_second()));
    call(&mut s, |k, cx, c, up| k.fn_rsb_write_second_low(cx, c, up)); // second.value = 10
    expect2!(s.settle(2000), "the write settles");
    expect2!((s.rsb_second() - 20.0).abs() < 0.001, format!("second comes back to first (it clamps the write to [first, to]): got {}", s.rsb_second()));
    expect2!((s.rsb_first() - 20.0).abs() < 0.001, format!("first stays where it was: got {}", s.rsb_first()));
});

// The symmetric case: first.value written past second comes back to second.
rdil_test!(ControlsPass10, range_slider_write_clamps_first_against_second, {
    let mut s = screen();
    call(&mut s, |k, cx, c, up| k.fn_rsb_write_first_high(cx, c, up)); // first.value = 95
    expect2!(s.settle(2000), "the write settles");
    expect2!((s.rsb_first() - 80.0).abs() < 0.001, format!("first comes back to second (it clamps the write to [from, second]): got {}", s.rsb_first()));
    expect2!((s.rsb_second() - 80.0).abs() < 0.001, format!("second stays where it was: got {}", s.rsb_second()));
});

// material2's Ripple is centred on the finger, whatever insets the Button keeps.
#[cfg(feature = "grab")]
rdil_test!(ControlsPass10, ripple_centred_on_the_finger_despite_insets, {
    let mut s = screen();
    let inset = s.qrip_top_inset() as f32;
    // Only a style whose buttons keep insets can show the offset.
    if inset < 4.0 {
        return;
    }
    let b = s.rect("#qrip");
    let before = s.grab();
    expect2!(before.ok(), "the screen grabs");
    let (bg_top, bg_bot) = (b.y + inset, b.y + b.h - s.qrip_bottom_inset() as f32);
    let (cx, cy) = (b.x + b.w * 0.5, (bg_top + bg_bot) * 0.5);
    s.press(0, cx, cy);
    s.frames(3);
    let during = s.grab();
    expect2!(during.ok(), "the pressed screen grabs");
    s.release(0, cx, cy);
    s.frames(40);
    let diff = |x: i32, y: i32| {
        let i = ((y * before.w + x) * 4) as usize;
        (0..3).map(|k| (i32::from(before.rgba[i + k]) - i32::from(during.rgba[i + k])).abs()).max().unwrap_or(0)
    };
    let (du, dd) = (diff(cx as i32, (cy - 12.0) as i32), diff(cx as i32, (cy + 12.0) as i32));
    expect2!((du - dd).abs() <= 2, format!("rows 12 dp above and below the finger changed alike (the wave is centred): above {du}, below {dd}"));
});

rdil_test_main!();
